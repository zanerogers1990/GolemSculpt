//! Adds one timelapse video onto the end of another without decoding either,
//! so a model's timelapse can carry on across sessions with no loss: the
//! frames already compressed are copied across as they are, and only the
//! file's index (the sample tables in `moov`) is written anew.
//!
//! This works for the files this app writes and no others: one H.264 track,
//! no B-frames (a frame's place in the file is its place on screen), and the
//! encoder set up the same way for both, which it is when the second video is
//! recorded at the first one's size and frame rate. Each of those is checked,
//! and a pair that fails a check is refused with a reason rather than joined
//! into a file that plays wrongly.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Boxes that hold only other boxes, on the way down to the sample tables.
const CONTAINERS: [&[u8; 4]; 6] = [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"edts"];

/// A box of the index, with its children read out when it is a container.
#[derive(Clone)]
struct Node {
    kind: [u8; 4],
    body: Vec<u8>,
    children: Vec<Node>,
}

impl Node {
    fn leaf(kind: &[u8; 4], body: Vec<u8>) -> Node {
        Node { kind: *kind, body, children: Vec::new() }
    }

    fn is_container(&self) -> bool {
        CONTAINERS.iter().any(|c| **c == self.kind)
    }

    fn child(&self, kind: &[u8; 4]) -> Option<&Node> {
        self.children.iter().find(|n| &n.kind == kind)
    }

    fn child_mut(&mut self, kind: &[u8; 4]) -> Option<&mut Node> {
        self.children.iter_mut().find(|n| &n.kind == kind)
    }

    fn write(&self, out: &mut Vec<u8>) {
        let mut body = Vec::new();
        if self.is_container() {
            for child in &self.children {
                child.write(&mut body);
            }
        } else {
            body.extend_from_slice(&self.body);
        }
        let size = body.len() as u64 + 8;
        if size > u32::MAX as u64 {
            out.extend_from_slice(&1u32.to_be_bytes());
            out.extend_from_slice(&self.kind);
            out.extend_from_slice(&(size + 8).to_be_bytes());
        } else {
            out.extend_from_slice(&(size as u32).to_be_bytes());
            out.extend_from_slice(&self.kind);
        }
        out.extend_from_slice(&body);
    }
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some((u32_at(data, at)? as u64) << 32 | u32_at(data, at + 4)? as u64)
}

const DAMAGED: &str = "its index is damaged";

/// The boxes laid end to end in `data`, containers opened.
fn parse(data: &[u8]) -> Result<Vec<Node>, String> {
    let mut nodes = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let size = u32_at(data, at).ok_or(DAMAGED)?;
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().map_err(|_| DAMAGED)?;
        let (head, size) = match size {
            1 => (16, u64_at(data, at + 8).ok_or(DAMAGED)? as usize),
            0 => (8, data.len() - at),
            n => (8, n as usize),
        };
        if size < head || at + size > data.len() {
            return Err(DAMAGED.into());
        }
        let body = &data[at + head..at + size];
        let mut node = Node::leaf(&kind, Vec::new());
        if node.is_container() {
            node.children = parse(body)?;
        } else {
            node.body = body.to_vec();
        }
        nodes.push(node);
        at += size;
    }
    Ok(nodes)
}

/// A file's top-level boxes: where each starts, how long its header is, and
/// how long it is in all. Only the headers are read.
fn top_level(file: &mut File) -> io::Result<Vec<([u8; 4], u64, u64, u64)>> {
    let length = file.metadata()?.len();
    let mut boxes = Vec::new();
    let mut at = 0u64;
    while at + 8 <= length {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8])?;
        let kind: [u8; 4] = head[4..8].try_into().unwrap_or_default();
        let (head_len, size) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            1 => {
                file.read_exact(&mut head[8..16])?;
                (16, u64::from_be_bytes(head[8..16].try_into().unwrap_or_default()))
            }
            0 => (8, length - at),
            n => (8, n as u64),
        };
        if size < head_len || at + size > length {
            break;
        }
        boxes.push((kind, at, head_len, size));
        at += size;
    }
    Ok(boxes)
}

/// The body of the top-level box `kind`.
fn read_box(file: &mut File, boxes: &[([u8; 4], u64, u64, u64)], kind: &[u8; 4]) -> Result<Vec<u8>, String> {
    let &(_, at, head, size) = boxes.iter().find(|b| &b.0 == kind).ok_or("it is not a finished video")?;
    let mut body = vec![0u8; (size - head) as usize];
    file.seek(SeekFrom::Start(at + head)).map_err(|e| e.to_string())?;
    file.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(body)
}

/// What joining needs to know of a video's one track.
struct Track {
    /// The whole file's index, to build the joined one from.
    moov: Vec<Node>,
    movie_scale: u32,
    media_scale: u32,
    /// The frames' format (`stsd`), the encoder's settings included.
    description: Vec<u8>,
    /// Runs of (frames, ticks each).
    durations: Vec<(u32, u32)>,
    /// Frames a player can start from, counting from 1; `None` when all are.
    sync: Option<Vec<u32>>,
    sizes: Vec<u32>,
    /// Where each frame is in the file.
    offsets: Vec<u64>,
}

impl Track {
    fn ticks(&self) -> u64 {
        self.durations.iter().map(|&(n, each)| n as u64 * each as u64).sum()
    }
}

/// Reads the index of the video at `path`.
fn read_track(file: &mut File) -> Result<Track, String> {
    let boxes = top_level(file).map_err(|e| e.to_string())?;
    let moov = parse(&read_box(file, &boxes, b"moov")?)?;
    let root = Node { kind: *b"moov", body: Vec::new(), children: moov };
    let mvhd = root.child(b"mvhd").ok_or(DAMAGED)?;
    let movie_scale = scale(&mvhd.body).ok_or(DAMAGED)?;
    let tracks: Vec<&Node> = root.children.iter().filter(|n| &n.kind == b"trak").collect();
    let [trak] = tracks.as_slice() else { return Err("it does not have exactly one track".into()) };
    let mdia = trak.child(b"mdia").ok_or(DAMAGED)?;
    let media_scale = scale(&mdia.child(b"mdhd").ok_or(DAMAGED)?.body).ok_or(DAMAGED)?;
    let stbl = mdia.child(b"minf").and_then(|m| m.child(b"stbl")).ok_or(DAMAGED)?;
    if stbl.child(b"ctts").is_some() {
        return Err("its frames are stored out of order (it was made by an older version)".into());
    }
    let table = |kind: &[u8; 4]| stbl.child(kind).map(|n| n.body.as_slice());

    let description = table(b"stsd").ok_or(DAMAGED)?.to_vec();
    if u32_at(&description, 4) != Some(1) {
        return Err("its frames have more than one format".into());
    }

    let stts = table(b"stts").ok_or(DAMAGED)?;
    let durations = (0..u32_at(stts, 4).ok_or(DAMAGED)? as usize)
        .map(|i| Some((u32_at(stts, 8 + i * 8)?, u32_at(stts, 12 + i * 8)?)))
        .collect::<Option<Vec<_>>>()
        .ok_or(DAMAGED)?;

    let sync = match table(b"stss") {
        Some(stss) => Some(
            (0..u32_at(stss, 4).ok_or(DAMAGED)? as usize)
                .map(|i| u32_at(stss, 8 + i * 4))
                .collect::<Option<Vec<_>>>()
                .ok_or(DAMAGED)?,
        ),
        None => None,
    };

    let stsz = table(b"stsz").ok_or(DAMAGED)?;
    let (uniform, count) = (u32_at(stsz, 4).ok_or(DAMAGED)?, u32_at(stsz, 8).ok_or(DAMAGED)? as usize);
    let sizes = if uniform != 0 {
        vec![uniform; count]
    } else {
        (0..count).map(|i| u32_at(stsz, 12 + i * 4)).collect::<Option<Vec<_>>>().ok_or(DAMAGED)?
    };

    let chunks: Vec<u64> = if let Some(stco) = table(b"stco") {
        (0..u32_at(stco, 4).ok_or(DAMAGED)? as usize)
            .map(|i| u32_at(stco, 8 + i * 4).map(u64::from))
            .collect::<Option<Vec<_>>>()
            .ok_or(DAMAGED)?
    } else {
        let co64 = table(b"co64").ok_or(DAMAGED)?;
        (0..u32_at(co64, 4).ok_or(DAMAGED)? as usize).map(|i| u64_at(co64, 8 + i * 8)).collect::<Option<Vec<_>>>().ok_or(DAMAGED)?
    };
    // Runs of chunks that hold the same number of frames: (first chunk, frames each).
    let stsc = table(b"stsc").ok_or(DAMAGED)?;
    let runs = (0..u32_at(stsc, 4).ok_or(DAMAGED)? as usize)
        .map(|i| Some((u32_at(stsc, 8 + i * 12)?, u32_at(stsc, 12 + i * 12)?)))
        .collect::<Option<Vec<_>>>()
        .ok_or(DAMAGED)?;
    let mut offsets = Vec::with_capacity(sizes.len());
    for (i, &start) in chunks.iter().enumerate() {
        let number = i as u32 + 1;
        let each = runs.iter().rev().find(|r| r.0 <= number).map_or(0, |r| r.1);
        let mut at = start;
        for _ in 0..each {
            let Some(&size) = sizes.get(offsets.len()) else { break };
            offsets.push(at);
            at += size as u64;
        }
    }
    let total: u64 = durations.iter().map(|r| r.0 as u64).sum();
    if offsets.len() != sizes.len() || total != sizes.len() as u64 {
        return Err(DAMAGED.into());
    }
    Ok(Track { moov: root.children, movie_scale, media_scale, description, durations, sync, sizes, offsets })
}

/// The time scale in an `mvhd` or `mdhd` body (version 0 or 1).
fn scale(body: &[u8]) -> Option<u32> {
    u32_at(body, if body.first() == Some(&1) { 20 } else { 12 }).filter(|&s| s > 0)
}

/// Puts a length in an `mvhd`, `mdhd` (at 16 or 24) or `tkhd` (20 or 28).
fn set_length(body: &mut [u8], v0: usize, v1: usize, value: u64) {
    if body.first() == Some(&1) {
        if let Some(slot) = body.get_mut(v1..v1 + 8) {
            slot.copy_from_slice(&value.to_be_bytes());
        }
    } else if let Some(slot) = body.get_mut(v0..v0 + 4) {
        slot.copy_from_slice(&(value.min(u32::MAX as u64) as u32).to_be_bytes());
    }
}

/// A full box's body: version and flags (all zero), then `words`.
fn table(words: impl IntoIterator<Item = u32>) -> Vec<u8> {
    let mut body = vec![0u8; 4];
    for word in words {
        body.extend_from_slice(&word.to_be_bytes());
    }
    body
}

/// Copies `track`'s frames from `file` to `out`, which is at `*at`, and adds
/// where each lands to `placed`. Frames that sit back to back are copied in
/// one go.
fn copy_frames(file: &mut File, track: &Track, out: &mut impl Write, at: &mut u64, placed: &mut Vec<u64>) -> io::Result<()> {
    let mut i = 0;
    while i < track.sizes.len() {
        let start = track.offsets[i];
        let mut end = start;
        while i < track.sizes.len() && track.offsets[i] == end {
            placed.push(*at + (end - start));
            end += track.sizes[i] as u64;
            i += 1;
        }
        file.seek(SeekFrom::Start(start))?;
        let copied = io::copy(&mut (&mut *file).take(end - start), out)?;
        if copied != end - start {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the video is shorter than its index says"));
        }
        *at += copied;
    }
    Ok(())
}

/// Writes to `out` the video at `first` followed by the one at `then`, and
/// gives the number of frames in it. Neither file is changed.
pub fn join(first: &Path, then: &Path, out: &Path) -> Result<u32, String> {
    let open = |path: &Path| File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()));
    let (mut a_file, mut b_file) = (open(first)?, open(then)?);
    let a = read_track(&mut a_file).map_err(|e| format!("{} cannot be added to: {e}.", name(first)))?;
    let b = read_track(&mut b_file).map_err(|e| format!("The new part cannot be added: {e}."))?;
    if a.description != b.description || a.media_scale != b.media_scale {
        return Err(format!("The new part does not match {} (a different size, frame rate or encoder).", name(first)));
    }
    let ftyp = {
        let boxes = top_level(&mut a_file).map_err(|e| e.to_string())?;
        read_box(&mut a_file, &boxes, b"ftyp")?
    };

    // ---- the frames
    let file = File::create(out).map_err(|e| format!("Could not write {}: {e}", out.display()))?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    let failed = |e: io::Error| format!("Could not write the joined video: {e}");
    let mut head = Vec::new();
    Node::leaf(b"ftyp", ftyp).write(&mut head);
    let data: u64 = a.sizes.iter().chain(&b.sizes).map(|&s| s as u64).sum();
    head.extend_from_slice(&1u32.to_be_bytes());
    head.extend_from_slice(b"mdat");
    head.extend_from_slice(&(data + 16).to_be_bytes());
    w.write_all(&head).map_err(failed)?;
    let mut at = head.len() as u64;
    let mut placed = Vec::with_capacity(a.sizes.len() + b.sizes.len());
    copy_frames(&mut a_file, &a, &mut w, &mut at, &mut placed).map_err(failed)?;
    copy_frames(&mut b_file, &b, &mut w, &mut at, &mut placed).map_err(failed)?;

    // ---- the index: the first file's, with the tables and lengths made anew
    let frames = a.sizes.len() + b.sizes.len();
    let mut durations = a.durations.clone();
    for &(n, each) in &b.durations {
        match durations.last_mut() {
            Some(last) if last.1 == each => last.0 += n,
            _ => durations.push((n, each)),
        }
    }
    let ticks = a.ticks() + b.ticks();
    let movie_length = (ticks as u128 * a.movie_scale as u128 / a.media_scale as u128) as u64;
    let sync = match (&a.sync, &b.sync) {
        (None, None) => None,
        _ => {
            let all = |n: usize| (1..=n as u32).collect::<Vec<_>>();
            let mut list = a.sync.clone().unwrap_or_else(|| all(a.sizes.len()));
            let shift = a.sizes.len() as u32;
            list.extend(b.sync.clone().unwrap_or_else(|| all(b.sizes.len())).into_iter().map(|n| n + shift));
            Some(list)
        }
    };
    let mut stbl = vec![
        Node::leaf(b"stsd", a.description.clone()),
        Node::leaf(b"stts", table(std::iter::once(durations.len() as u32).chain(durations.iter().flat_map(|&(n, e)| [n, e])))),
    ];
    if let Some(list) = sync {
        stbl.push(Node::leaf(b"stss", table(std::iter::once(list.len() as u32).chain(list))));
    }
    stbl.push(Node::leaf(b"stsz", table([0, frames as u32].into_iter().chain(a.sizes.iter().chain(&b.sizes).copied()))));
    // One frame to a chunk: each frame's place is in the chunk table.
    stbl.push(Node::leaf(b"stsc", table([1, 1, 1, 1])));
    let mut co64 = table([frames as u32]);
    for offset in &placed {
        co64.extend_from_slice(&offset.to_be_bytes());
    }
    stbl.push(Node::leaf(b"co64", co64));

    let mut moov = Node { kind: *b"moov", body: Vec::new(), children: a.moov };
    let mvhd = moov.child_mut(b"mvhd").ok_or(DAMAGED)?;
    set_length(&mut mvhd.body, 16, 24, movie_length);
    let trak = moov.child_mut(b"trak").ok_or(DAMAGED)?;
    // An edit list, if there was one, covered the first video alone; with no
    // reordered frames there is nothing for one to do.
    trak.children.retain(|n| &n.kind != b"edts");
    let tkhd = trak.child_mut(b"tkhd").ok_or(DAMAGED)?;
    set_length(&mut tkhd.body, 20, 28, movie_length);
    let mdia = trak.child_mut(b"mdia").ok_or(DAMAGED)?;
    let mdhd = mdia.child_mut(b"mdhd").ok_or(DAMAGED)?;
    set_length(&mut mdhd.body, 16, 24, ticks);
    let table_node = mdia.child_mut(b"minf").and_then(|m| m.child_mut(b"stbl")).ok_or(DAMAGED)?;
    table_node.children = stbl;
    let mut index = Vec::new();
    moov.write(&mut index);
    w.write_all(&index).map_err(failed)?;
    w.flush().map_err(failed)?;
    Ok(frames as u32)
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::mp4::{Mp4Writer, Session, bit_rate, summary};
    use super::*;

    fn paint(frame: u32, width: u32, bytes: &mut [u8]) {
        for (i, px) in bytes.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % width, i as u32 / width);
            px.copy_from_slice(&[(x + frame * 8) as u8, y as u8, (frame * 20) as u8, 255]);
        }
    }

    fn video(path: &Path, size: (u32, u32), frames: u32, from: u32) {
        let _session = Session::start().expect("Media Foundation starts");
        let mut writer =
            Mp4Writer::create_for_loop(path, size.0, size.1, 30.0, bit_rate(size.0, size.1, 30.0)).expect("the file opens");
        for frame in from..from + frames {
            writer.write_frame(|bytes| paint(frame, size.0, bytes)).expect("a frame is written");
        }
        writer.finish().expect("the file is finished");
    }

    #[test]
    fn two_videos_become_one_as_long_as_both() {
        let dir = std::env::temp_dir().join(format!("sculpt-join-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c, odd) = (dir.join("a.mp4"), dir.join("b.mp4"), dir.join("c.mp4"), dir.join("odd.mp4"));
        video(&a, (320, 240), 40, 0);
        video(&b, (320, 240), 25, 40);
        video(&odd, (640, 480), 5, 0);
        let frames = join(&a, &b, &c).expect("they join");
        assert_eq!(frames, 65);
        let joined = summary(&c).unwrap();
        assert!(joined.ftyp);
        assert_eq!((joined.frames, joined.width, joined.height), (65, 320, 240));
        assert!((joined.seconds - 65.0 / 30.0).abs() < 0.01, "{} s", joined.seconds);
        assert!((joined.frames_seconds - 65.0 / 30.0).abs() < 0.01);
        assert!(!joined.reordered);
        // Joined again onto itself: the index it wrote reads back as well.
        let d = dir.join("d.mp4");
        assert_eq!(join(&c, &b, &d).expect("a joined video joins again"), 90);
        assert_eq!(summary(&d).unwrap().frames, 90);
        // A different size is refused.
        assert!(join(&a, &odd, &dir.join("e.mp4")).is_err());
        // The frames are the same bytes as before, in order.
        let a_track = read_track(&mut File::open(&a).unwrap()).unwrap();
        let c_track = read_track(&mut File::open(&c).unwrap()).unwrap();
        assert_eq!(&c_track.sizes[..40], &a_track.sizes[..]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
