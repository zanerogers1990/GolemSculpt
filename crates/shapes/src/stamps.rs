//! Text and pictures as shapes: words set in one of the system's fonts, or a black-and-white
//! picture from a file, measured once into a [`Stamp`] that the build stands up as it does an
//! Outline's drawing. A stamp keeps what it was made from in its note, so the panel can show the
//! words again and change them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use glam::Vec3;
use sculpt_solid::stamp::FINE;
use sculpt_solid::{Build, Kind, Piece, Stamp};
use sculpt_toolkit::theme::{self, ButtonStyle};
use sculpt_toolkit::Ctx;

use crate::panel::ACCENT_SHAPES;
use crate::tool::ShapesTool;

/// The font there always is: the interface's own.
pub(crate) const PLAIN: &str = "Plain";
/// The fonts words can be set in, as the panel calls them, each with the system's font files that
/// are it: the first one found is used.
const FONTS: [(&str, &[&str]); 6] = [
    ("Bold", &["segoeuib.ttf", "arialbd.ttf"]),
    ("Heavy", &["ariblk.ttf", "seguibl.ttf"]),
    ("Tall", &["impact.ttf"]),
    ("Serif", &["georgiab.ttf", "timesbd.ttf"]),
    ("Typewriter", &["consolab.ttf", "courbd.ttf"]),
    ("Script", &["segoescb.ttf", "comicbd.ttf"]),
];
/// The words a new text shape starts as.
pub(crate) const FIRST_WORDS: &str = "Text";
/// How many of a stamp's fine cells tall a line of words is drawn, and how long at most: longer
/// words are drawn smaller to fit. Short of the most a stamp can be, for the letters that reach
/// past their place.
const LINE: f32 = 512.0;
const LONGEST: f32 = 3800.0;
/// The smallest a line may be drawn and still keep its letters' strokes.
const SMALLEST_LINE: f32 = 100.0;
/// The most letters of one text shape.
pub(crate) const MOST_LETTERS: usize = 60;
/// A picture is read at this many dots along its longer side at most, and a small one has each of
/// its dots made several, to this many at least, so its squares stay square. Each dot is then
/// [`FINE`] of the stamp's fine cells each way, the shape's edge found between the dots.
const PICTURE_SIDE: u32 = 480;
const SMALL_PICTURE: usize = 128;
/// The largest picture file that is read.
const MOST_BYTES: u64 = 64 << 20;

/// What a stamp was made from, as its note keeps it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Source {
    Text { font: String, words: String },
    /// A picture by its file's name, and whether what was its background is the shape.
    Picture { name: String, swapped: bool },
}

fn note(source: &Source) -> String {
    match source {
        Source::Text { font, words } => format!("text\n{font}\n{words}"),
        Source::Picture { name, swapped } => format!("picture\n{}\n{name}", *swapped as u8),
    }
}

/// What `stamp` was made from; None for one this tool did not make.
pub(crate) fn source(stamp: &Stamp) -> Option<Source> {
    let mut parts = stamp.note().splitn(3, '\n');
    match (parts.next()?, parts.next()?, parts.next()?) {
        ("text", font, words) => Some(Source::Text { font: font.to_owned(), words: words.to_owned() }),
        ("picture", swapped, name) => Some(Source::Picture { name: name.to_owned(), swapped: swapped == "1" }),
        _ => None,
    }
}

/// What a shape of this stamp is called to start with: its words, or its picture's name.
pub(crate) fn stamp_name(stamp: &Stamp) -> Option<String> {
    let name = match source(stamp)? {
        Source::Text { words, .. } => words,
        Source::Picture { name, .. } => name,
    };
    let name = crate::shapes::clean_name(&name.chars().take(24).collect::<String>());
    (!name.is_empty()).then_some(name)
}

fn system_font(name: &str) -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot"))?).join("Fonts");
    let (_, files) = FONTS.iter().find(|(known, _)| known.eq_ignore_ascii_case(name.trim()))?;
    files.iter().map(|file| folder.join(file)).find(|path| path.is_file())
}

/// The fonts there are on this computer, the plain one last.
pub(crate) fn fonts() -> &'static [&'static str] {
    static FOUND: OnceLock<Vec<&'static str>> = OnceLock::new();
    FOUND.get_or_init(|| FONTS.iter().map(|(name, _)| *name).filter(|name| system_font(name).is_some()).chain([PLAIN]).collect())
}

/// The font a word names: one of [`fonts`] in any case, or the whole path of a font file.
fn font_word(given: &str) -> Result<String, String> {
    let given = given.trim();
    if let Some(known) = fonts().iter().find(|known| known.eq_ignore_ascii_case(given)) {
        return Ok((*known).to_owned());
    }
    let path = Path::new(given);
    let is_font = path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["ttf", "otf", "ttc"].iter().any(|known| known.eq_ignore_ascii_case(e)));
    if is_font && path.is_file() {
        return Ok(given.to_owned());
    }
    Err(format!("font is one of {}, or the whole path of a .ttf or .otf file.", fonts().join(", ")))
}

/// A font read and kept for the rest of the session.
fn loaded(font: &str) -> Result<Arc<FontVec>, String> {
    static LOADED: OnceLock<Mutex<HashMap<String, Arc<FontVec>>>> = OnceLock::new();
    let kept = LOADED.get_or_init(Default::default);
    if let Some(font) = kept.lock().ok().and_then(|kept| kept.get(font).cloned()) {
        return Ok(font);
    }
    let unread = || "That font could not be read.".to_owned();
    let bytes = if font == PLAIN {
        egui::FontDefinitions::default().font_data.get("Ubuntu-Light").map(|data| data.font.to_vec()).ok_or_else(unread)?
    } else {
        std::fs::read(system_font(font).unwrap_or_else(|| PathBuf::from(font))).map_err(|_| unread())?
    };
    let made = Arc::new(FontVec::try_from_vec(bytes).map_err(|_| unread())?);
    if let Ok(mut kept) = kept.lock() {
        kept.insert(font.to_owned(), made.clone());
    }
    Ok(made)
}

/// The words as a stamp keeps them: one line, no more than [`MOST_LETTERS`].
fn clean_words(words: &str) -> String {
    let line: String = words.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control()).collect();
    line.trim().chars().take(MOST_LETTERS).collect::<String>().trim_end().to_owned()
}

/// Words set in a font, as a stamp: one line as tall as the font's own, so letters keep their size
/// whatever the words are, and as wide as its ink.
pub(crate) fn text_stamp(words: &str, font: &str) -> Result<Arc<Stamp>, String> {
    let words = clean_words(words);
    if words.is_empty() {
        return Err("Type the words first.".into());
    }
    let font = font_word(font)?;
    let face = loaded(&font)?;
    let mut size = LINE;
    let set = |size: f32| {
        let scaled = face.as_scaled(PxScale::from(size));
        let (mut caret, mut last, mut glyphs) = (0.0f32, None, Vec::new());
        for c in words.chars() {
            let id = scaled.glyph_id(c);
            if let Some(last) = last {
                caret += scaled.kern(last, id);
            }
            glyphs.push(id.with_scale_and_position(size, point(caret, scaled.ascent())));
            caret += scaled.h_advance(id);
            last = Some(id);
        }
        (caret, (scaled.ascent() - scaled.descent()).ceil(), glyphs)
    };
    let (mut length, mut line, mut glyphs) = set(size);
    if length > LONGEST {
        size *= LONGEST / length;
        if size < SMALLEST_LINE {
            return Err("That is a lot of words for one shape: use fewer, or make two.".into());
        }
        (length, line, glyphs) = set(size);
    }
    let _ = length;
    let drawn: Vec<_> = glyphs.into_iter().filter_map(|glyph| face.outline_glyph(glyph)).collect();
    if drawn.is_empty() {
        return Err("This font has no letters for those words: try another font.".into());
    }
    // As wide as the ink; as tall as the line, and more where a letter goes over it.
    let (mut left, mut right, mut top, mut bottom) = (f32::MAX, f32::MIN, 0.0f32, line);
    for glyph in &drawn {
        let bounds = glyph.px_bounds();
        (left, right) = (left.min(bounds.min.x), right.max(bounds.max.x));
        (top, bottom) = (top.min(bounds.min.y), bottom.max(bounds.max.y));
    }
    let (left, top) = (left.floor() as i32, top.floor() as i32);
    let (width, height) = ((right.ceil() as i32 - left).max(1) as usize, (bottom.ceil() as i32 - top).max(1) as usize);
    let mut cover = vec![0.0f32; width * height];
    for glyph in &drawn {
        let bounds = glyph.px_bounds();
        let (x0, y0) = (bounds.min.x as i32 - left, bounds.min.y as i32 - top);
        glyph.draw(|x, y, c| {
            let (x, y) = (x as i32 + x0, y as i32 + y0);
            if (0..width as i32).contains(&x) && (0..height as i32).contains(&y) {
                let cell = &mut cover[x as usize + y as usize * width];
                *cell = (*cell + c).min(1.0);
            }
        });
    }
    let filled: Vec<bool> = cover.iter().map(|&c| c >= 0.5).collect();
    Stamp::from_mask(width, height, filled, &note(&Source::Text { font, words })).map_err(|_| "Those words make no shape in this font: try another font.".to_owned())
}

/// The shape in a picture, from each dot's brightness and how solid it is: the size of its mask
/// and the mask's cells, cut down to the shape with a dot of margin round it. A picture with
/// see-through parts is its solid parts; any other is split into dark and light, and the shape is
/// whichever is not round the picture's edge. The edge is found between the dots, from how far
/// each is one or the other, so a soft-edged picture gives a smooth shape and not a stepped one.
fn picture_mask(width: usize, height: usize, pixels: &[[u8; 2]]) -> Result<(usize, usize, Vec<bool>), String> {
    let flat = || "There is no shape to find in that picture: use one with a dark shape on a light background, or a see-through background.".to_owned();
    if width == 0 || height == 0 || pixels.len() != width * height {
        return Err(flat());
    }
    let clear = pixels.iter().filter(|p| p[1] < 128).count();
    // How much of the shape each dot is, 0 to 1.
    let level: Vec<f32> = if clear * 50 >= pixels.len() {
        pixels.iter().map(|p| p[1] as f32 / 255.0).collect()
    } else {
        // The brightness that best splits the picture in two (Otsu), and each half's own.
        let mut counts = [0u32; 256];
        for p in pixels {
            counts[p[0] as usize] += 1;
        }
        let total = pixels.len() as f64;
        let sum: f64 = counts.iter().enumerate().map(|(v, &n)| v as f64 * n as f64).sum();
        let (mut below, mut sum_below, mut best, mut dark, mut light) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut cut = 0usize;
        for (v, &n) in counts.iter().enumerate() {
            below += n as f64;
            sum_below += v as f64 * n as f64;
            if below == 0.0 || below == total {
                continue;
            }
            let (low, high) = (sum_below / below, (sum - sum_below) / (total - below));
            let score = below * (total - below) * (low - high) * (low - high);
            if score > best {
                (best, cut, dark, light) = (score, v, low, high);
            }
        }
        if best == 0.0 || light - dark < 8.0 {
            return Err(flat());
        }
        let edge = (0..width).flat_map(|x| [x, x + (height - 1) * width]).chain((0..height).flat_map(|y| [y * width, y * width + width - 1]));
        let (mut dark_edge, mut all_edge) = (0usize, 0usize);
        for cell in edge {
            dark_edge += (pixels[cell][0] as usize <= cut) as usize;
            all_edge += 1;
        }
        let dark_is_shape = dark_edge * 2 < all_edge;
        let (dark, light) = (dark as f32, light as f32);
        pixels.iter().map(|p| ((light - p[0] as f32) / (light - dark)).clamp(0.0, 1.0)).map(|d| if dark_is_shape { d } else { 1.0 - d }).collect()
    };
    // Cut down to the dots that are more shape than not.
    let (mut x0, mut x1, mut y0, mut y1) = (width, 0, height, 0);
    for (cell, _) in level.iter().enumerate().filter(|(_, l)| **l >= 0.5) {
        let (x, y) = (cell % width, cell / width);
        (x0, x1, y0, y1) = (x0.min(x), x1.max(x + 1), y0.min(y), y1.max(y + 1));
    }
    if x0 >= x1 || y0 >= y1 {
        return Err(flat());
    }
    // A small picture's dots are made several each, so its squares stay square.
    let times = SMALL_PICTURE.div_ceil((x1 - x0).max(y1 - y0)).max(1);
    let (w, h) = ((x1 - x0) * times, (y1 - y0) * times);
    // The dots kept and two more all round them, for the blending below: nothing beyond the picture.
    let across = w + 4;
    let mut dots: Vec<f32> = (0..across * (h + 4))
        .map(|at| {
            let (x, y) = ((at % across) as i32 - 2, (at / across) as i32 - 2);
            let (px, py) = (x0 as i32 + x.div_euclid(times as i32), y0 as i32 + y.div_euclid(times as i32));
            if (0..width as i32).contains(&px) && (0..height as i32).contains(&py) { level[px as usize + py as usize * width] } else { 0.0 }
        })
        .collect();
    // A picture of hard dots, each all shape or none of it, has steps along every slanting edge.
    // Each dot blended a little with those round it turns the steps into a slope; a dot of the
    // shape that this would lose (a line one dot wide) is kept whole.
    let soft = dots.iter().filter(|l| (0.15..0.85).contains(*l)).count();
    let on_edge = (0..dots.len()).filter(|&at| at % across > 0 && at >= across && ((dots[at] >= 0.5) != (dots[at - 1] >= 0.5) || (dots[at] >= 0.5) != (dots[at - across] >= 0.5))).count();
    if soft * 10 < on_edge {
        let hard = dots.clone();
        let get = |x: usize, y: usize| hard[x.min(across - 1) + y.min(h + 3) * across];
        for (at, dot) in dots.iter_mut().enumerate() {
            let (x, y) = (at % across, at / across);
            let (l, u) = (x.saturating_sub(1), y.saturating_sub(1));
            let blended = (4.0 * get(x, y) + 2.0 * (get(l, y) + get(x + 1, y) + get(x, u) + get(x, y + 1)) + get(l, u) + get(x + 1, u) + get(l, y + 1) + get(x + 1, y + 1)) / 16.0;
            *dot = if get(x, y) >= 0.5 && blended < 0.53 { 1.0 } else { blended };
        }
    }
    let dot = |x: i32, y: i32| dots[(x + 2) as usize + (y + 2) as usize * across];
    // Each dot FINE cells each way, and a dot of margin all round for an edge that lies just past
    // the last dots: a cell is shape where the dots round it, blended, are more shape than not.
    let (fine_w, fine_h) = ((w + 2) * FINE, (h + 2) * FINE);
    let along = |cell: usize| {
        let g = (cell as f32 + 0.5) / FINE as f32 - 1.5;
        (g.floor() as i32, g - g.floor())
    };
    let cells = (0..fine_w * fine_h)
        .map(|cell| {
            let ((x, tx), (y, ty)) = (along(cell % fine_w), along(cell / fine_w));
            let (top, bottom) = (dot(x, y) + (dot(x + 1, y) - dot(x, y)) * tx, dot(x, y + 1) + (dot(x + 1, y + 1) - dot(x, y + 1)) * tx);
            top + (bottom - top) * ty >= 0.5
        })
        .collect();
    Ok((fine_w, fine_h, cells))
}

/// A picture file as a stamp.
pub(crate) fn picture_stamp(path: &Path) -> Result<Arc<Stamp>, String> {
    let unread = || "That file could not be read as a picture: use a PNG, a JPEG or a BMP.".to_owned();
    let size = std::fs::metadata(path).map_err(|_| "That picture could not be found.".to_owned())?.len();
    if size > MOST_BYTES {
        return Err("That picture file is very big: save a smaller copy of it and use that.".into());
    }
    let image = image::open(path).map_err(|_| unread())?;
    let image = if image.width().max(image.height()) > PICTURE_SIDE { image.thumbnail(PICTURE_SIDE, PICTURE_SIDE) } else { image };
    let cells = image.to_luma_alpha8();
    let pixels: Vec<[u8; 2]> = cells.as_raw().chunks_exact(2).map(|p| [p[0], p[1]]).collect();
    let (width, height, filled) = picture_mask(cells.width() as usize, cells.height() as usize, &pixels)?;
    let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("Picture").to_owned();
    Stamp::from_mask(width, height, filled, &note(&Source::Picture { name, swapped: false }))
}

/// A picture's stamp with its inside and outside swapped: what was background is the shape.
pub(crate) fn swapped(stamp: &Stamp) -> Result<Arc<Stamp>, String> {
    let Some(Source::Picture { name, swapped }) = source(stamp) else { return Err("Only a picture's inside and outside can be swapped.".into()) };
    // Inside the picture's own frame: the margin round it stays empty.
    let (width, height) = stamp.size();
    let framed = |cell: usize| (FINE..width.saturating_sub(FINE)).contains(&(cell % width)) && (FINE..height.saturating_sub(FINE)).contains(&(cell / width));
    let filled: Vec<bool> = stamp.filled().iter().enumerate().map(|(cell, on)| !on && framed(cell)).collect();
    // A few cells at its corners are not a shape.
    let full = || "This picture fills its whole frame: there is nothing outside it to swap to.".to_owned();
    if filled.iter().filter(|on| **on).count() < (width * height / 500).max(64) {
        return Err(full());
    }
    Stamp::from_mask(width, height, filled, &note(&Source::Picture { name, swapped: !swapped })).map_err(|_| full())
}

/// A stamp piece's half sizes when the longer side of its picture is 1: as wide against deep as
/// the picture, and a fraction of its smaller side thick.
pub(crate) fn unit_half(stamp: &Stamp) -> Vec3 {
    let aspect = stamp.aspect().clamp(0.02, 50.0);
    let (x, z) = if aspect >= 1.0 { (1.0, 1.0 / aspect) } else { (aspect, 1.0) };
    Vec3::new(x, 0.3 * x.min(z), z)
}

/// Makes `piece` a shape of `stamp`, its longer side `radius` from the middle.
pub(crate) fn put_on(piece: &mut Piece, stamp: &Stamp, radius: f32) {
    piece.sculpt = stamp.key();
    piece.half = unit_half(stamp) * radius;
}

/// Has the build keep `stamp` alive, and lets go of the stamps no piece uses any more.
pub(crate) fn keep(build: &mut Build, stamp: &Arc<Stamp>) {
    let pieces = &build.pieces;
    build.stamps.retain(|kept| pieces.iter().any(|p| p.kind == Kind::Stamp && p.sculpt == kept.key()));
    if !build.stamps.iter().any(|kept| kept.key() == stamp.key()) {
        build.stamps.push(stamp.clone());
    }
}

/// The picture file the user chooses; None when they back out.
#[cfg(not(target_arch = "wasm32"))]
fn ask_for_picture() -> Option<PathBuf> {
    rfd::FileDialog::new().set_title("Use a Picture").add_filter("Pictures", &["png", "jpg", "jpeg", "bmp"]).pick_file()
}

#[cfg(target_arch = "wasm32")]
fn ask_for_picture() -> Option<PathBuf> {
    None
}

/// Whether pictures can be chosen from files here.
pub(crate) const HAS_PICTURES: bool = cfg!(not(target_arch = "wasm32"));

impl ShapesTool {
    /// Arms a stamp as a tile arms its shape: the next press places it.
    pub(crate) fn arm_stamp(&mut self, stamp: Arc<Stamp>) {
        self.armed = Some(Kind::Stamp);
        self.armed_part = None;
        self.armed_stamp = Some(stamp);
    }

    /// Whether a stamp is armed, and whether it is words (not a picture).
    pub(crate) fn armed_text(&self) -> Option<bool> {
        let stamp = self.armed_stamp.as_ref().filter(|_| self.armed == Some(Kind::Stamp))?;
        Some(matches!(source(stamp), Some(Source::Text { .. })))
    }

    /// The Text tile: arms a line of words in the font used last, or lets go of it.
    pub(crate) fn tap_text(&mut self, cx: &mut Ctx) {
        if self.armed_text() == Some(true) {
            self.armed = None;
            return;
        }
        let font = if fonts().contains(&self.text_font.as_str()) { self.text_font.clone() } else { fonts()[0].to_owned() };
        match text_stamp(FIRST_WORDS, &font) {
            Ok(stamp) => self.arm_stamp(stamp),
            Err(e) => self.say(cx, e, false),
        }
    }

    /// The Picture tile: asks for a picture file and arms it, or lets go of the one armed.
    pub(crate) fn tap_picture(&mut self, cx: &mut Ctx) {
        if self.armed_text() == Some(false) {
            self.armed = None;
            return;
        }
        let Some(path) = ask_for_picture() else { return };
        match picture_stamp(&path) {
            Ok(stamp) => self.arm_stamp(stamp),
            Err(e) => self.say(cx, e, false),
        }
    }

    /// Gives the shape at `index` another stamp, as wide for its height as the new picture is where
    /// the old one was (a shape that had been stretched stays stretched as much).
    pub(crate) fn change_stamp(&mut self, cx: &Ctx, index: usize, stamp: Arc<Stamp>, fresh: bool) {
        self.panel_stamp_edit(cx, fresh, |shapes| {
            let Some(piece) = shapes.build.pieces.get_mut(index).filter(|p| p.kind == Kind::Stamp) else { return };
            let was = sculpt_solid::stamp::find(piece.sculpt).map_or(piece.half.x / piece.half.z.max(1e-6), |old| old.aspect());
            piece.half.x = (piece.half.x * stamp.aspect() / was.max(1e-6)).max(1e-4);
            piece.sculpt = stamp.key();
            keep(&mut shapes.build, &stamp);
        });
    }

    fn panel_stamp_edit(&mut self, cx: &Ctx, fresh: bool, change: impl FnOnce(&mut crate::shapes::Shapes)) {
        let before = self.session.snapshot();
        change(&mut self.session.shapes);
        for piece in &mut self.session.shapes.build.pieces {
            *piece = piece.sane();
        }
        self.session.changed(before, cx.time, fresh);
    }

    /// The rows of a stamp shape in the panel: its words and font, or its picture.
    pub(crate) fn stamp_rows(&mut self, ui: &mut egui::Ui, cx: &mut Ctx, index: usize, piece: &Piece) {
        let Some(stamp) = sculpt_solid::stamp::find(piece.sculpt) else {
            theme::line(ui, "This shape's picture is missing.", theme::ERROR);
            return;
        };
        match source(&stamp) {
            Some(Source::Text { font, words }) => {
                theme::heading(ui, "Text");
                // The box keeps what is being typed, also while that makes no shape (nothing yet).
                if self.typing.0 != piece.sculpt {
                    self.typing = (piece.sculpt, words.clone());
                }
                let r = theme::text_field(ui, &mut self.typing.1, ui.available_width());
                // A shape just placed: the box takes the keyboard with its words picked whole, so
                // the first letter typed takes the place of the stand-in word. Not before the press
                // that placed it is over: a click anywhere else takes the keyboard from a box.
                if self.focus_words && ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                    ui.ctx().request_repaint();
                } else if std::mem::take(&mut self.focus_words) {
                    r.request_focus();
                    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), r.id).unwrap_or_default();
                    let end = egui::text::CCursor::new(self.typing.1.chars().count());
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                    state.store(ui.ctx(), r.id);
                }
                if r.lost_focus() {
                    // What was typed and made no shape gives way to the words the shape has.
                    self.typing.0 = 0;
                }
                let r = theme::tip(r, cx.tips, "The words this shape is: type here and it follows. Set it to Raise or Inset to letter a surface.");
                if r.changed() {
                    if let Ok(new) = text_stamp(&self.typing.1, &font) {
                        self.typing.0 = new.key();
                        if new.key() != stamp.key() {
                            self.change_stamp(cx, index, new, false);
                        }
                    }
                }
                let gap = 6.0;
                for row in fonts().chunks(4) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        // A row's buttons fill it: the last row's fewer are wider, for its longer names.
                        let width = theme::row_width(ui, row.len(), gap);
                        for &name in row {
                            let style = ButtonStyle { active: (name == font).then_some(ACCENT_SHAPES), ..Default::default() };
                            let r = theme::button(ui, width, name, style);
                            if theme::tip(r, cx.tips, "The lettering the words are set in.").clicked() && name != font {
                                match text_stamp(&words, name) {
                                    Ok(new) => {
                                        self.text_font = name.to_owned();
                                        self.typing.0 = new.key();
                                        self.change_stamp(cx, index, new, true);
                                    }
                                    Err(e) => self.say(cx, e, false),
                                }
                            }
                        }
                    });
                }
            }
            Some(Source::Picture { name, .. }) => {
                theme::heading(ui, "Picture");
                theme::line(ui, &name, theme::TEXT());
                let gap = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let width = theme::row_width(ui, 2, gap);
                    if HAS_PICTURES {
                        let r = theme::button(ui, width, "Change Picture...", ButtonStyle::default());
                        if theme::tip(r, cx.tips, "Choose another picture file for this shape: it stays where it is.").clicked() {
                            if let Some(path) = ask_for_picture() {
                                match picture_stamp(&path) {
                                    Ok(new) => self.change_stamp(cx, index, new, true),
                                    Err(e) => self.say(cx, e, false),
                                }
                            }
                        }
                    }
                    let r = theme::button(ui, width, "Swap Inside", ButtonStyle::default());
                    if theme::tip(r, cx.tips, "Swap what is shape and what is background: use it when the picture came in the wrong way round.").clicked() {
                        match swapped(&stamp) {
                            Ok(new) => self.change_stamp(cx, index, new, true),
                            Err(e) => self.say(cx, e, false),
                        }
                    }
                });
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_a_stamp_as_wide_as_they_are_long() {
        let short = text_stamp("  Ab ", PLAIN).unwrap();
        let long = text_stamp("Abracadabra", PLAIN).unwrap();
        assert_eq!(source(&short), Some(Source::Text { font: PLAIN.to_owned(), words: "Ab".to_owned() }));
        // One line each, the same height; the longer one wider.
        assert_eq!(short.size().1, long.size().1);
        assert!(long.size().0 > 3 * short.size().0, "{:?} and {:?}", short.size(), long.size());
        assert!(long.aspect() > 3.0 && long.size().1 >= 500);
        // There is ink, and there is paper between the letters.
        let filled = long.filled().iter().filter(|on| **on).count() as f32 / (long.size().0 * long.size().1) as f32;
        assert!((0.05..0.6).contains(&filled), "{filled} of it is ink");
        assert_eq!(stamp_name(&long).as_deref(), Some("Abracadabra"));
        // The same words are the same stamp; a font by any case; a font there is not.
        assert_eq!(text_stamp("Abracadabra", "plain").unwrap().key(), long.key());
        assert!(text_stamp("Ab", "No Such Font").unwrap_err().contains("Plain"));
        assert!(text_stamp("   ", PLAIN).is_err());
        // Many words are drawn smaller to fit, and too many are turned away.
        let many = text_stamp(&"Wide words ".repeat(5), PLAIN).unwrap();
        assert!(many.size().0 <= sculpt_solid::stamp::MAX_SIDE && many.size().1 < long.size().1);
        assert_eq!(clean_words(&"x".repeat(200)).len(), MOST_LETTERS);
        assert_eq!(clean_words("two\nlines\there"), "two lines here");
        // Every font this computer has sets words.
        for font in fonts() {
            let set = text_stamp("Golem 42", font).unwrap_or_else(|e| panic!("{font}: {e}"));
            assert!(set.aspect() > 2.0, "{font}");
        }
    }

    /// A picture `width` by `height` of `back`, with a block of `ink` from (x0, y0) to (x1, y1).
    fn block(width: usize, height: usize, back: [u8; 2], ink: [u8; 2], [x0, y0, x1, y1]: [usize; 4]) -> Vec<[u8; 2]> {
        (0..width * height).map(|cell| if (x0..x1).contains(&(cell % width)) && (y0..y1).contains(&(cell / width)) { ink } else { back }).collect()
    }

    #[test]
    fn a_pictures_shape_is_what_is_not_round_its_edge() {
        // Dark on light, light on dark, and solid on see-through: the block each time.
        for (back, ink) in [([240, 255], [20, 255]), ([10, 255], [200, 255]), ([0, 0], [255, 255]), ([255, 0], [0, 255])] {
            // Each of its dots four cells each way, and a dot of margin round it.
            let (width, height, cells) = picture_mask(400, 300, &block(400, 300, back, ink, [100, 50, 300, 150])).unwrap();
            assert_eq!((width, height), (808, 408), "{back:?} {ink:?}");
            // All of it but a few cells at each corner, which the blending rounds off.
            let count = cells.iter().filter(|on| **on).count();
            assert!((800 * 400 - 60..=800 * 400).contains(&count), "{count}");
            assert!(!cells[3 + 100 * 808] && cells[4 + 100 * 808] && cells[803 + 300 * 808] && !cells[804 + 300 * 808]);
        }
        // A frame: cut down to it, its hole kept.
        let mut frame = block(300, 300, [255, 255], [0, 255], [50, 50, 250, 250]);
        for (cell, pixel) in frame.iter_mut().enumerate() {
            if (100..200).contains(&(cell % 300)) && (100..200).contains(&(cell / 300)) {
                *pixel = [255, 255];
            }
        }
        let (width, height, cells) = picture_mask(300, 300, &frame).unwrap();
        assert_eq!((width, height), (808, 808));
        let count = cells.iter().filter(|on| **on).count();
        assert!(cells[10 + 10 * 808] && !cells[404 + 404 * 808] && (30_000 * 16 - 100..=30_000 * 16 + 100).contains(&count), "{count}");
        // A small picture is made bigger, square by square.
        let (width, height, cells) = picture_mask(16, 16, &block(16, 16, [255, 255], [0, 255], [4, 4, 12, 8])).unwrap();
        assert_eq!((width, height), (130 * 4, 66 * 4));
        let count = cells.iter().filter(|on| **on).count();
        assert!((128 * 64 * 16 - 60..=128 * 64 * 16).contains(&count), "{count}");
        // A soft edge is found between the dots: a column of dots a quarter shape past the block's
        // side moves that side out by a part of a dot, here one cell.
        let mut soft = block(300, 300, [255, 255], [0, 255], [50, 50, 250, 250]);
        for y in 50..250 {
            soft[250 + y * 300] = [191, 255];
        }
        let (width, _, cells) = picture_mask(300, 300, &soft).unwrap();
        assert_eq!(width, 808);
        let row = &cells[404 * width..][..width];
        assert_eq!(row.iter().filter(|on| **on).count(), 800 + 1, "soft already, so left as it is");
        // Hard dots along a slant: the steps become a slope, so no run of the edge is level for long.
        let slant: Vec<[u8; 2]> = (0..300 * 300).map(|at| if (60..240).contains(&(at % 300)) && (at / 300) as f32 > 100.0 + (at % 300) as f32 / 5.0 && at / 300 < 250 { [0, 255] } else { [255, 255] }).collect();
        let (width, height, cells) = picture_mask(300, 300, &slant).unwrap();
        let top = |x: usize| (0..height).find(|&y| cells[x + y * width]).unwrap_or(height);
        let level = (200..600).filter(|&x| top(x) == top(x + 1)).count();
        assert!(level < 340, "{level} of 400 cells along the slant are level with the next: steps would be 380");
        // A line one dot wide is not lost to the blending.
        let (width, _, cells) = picture_mask(300, 300, &block(300, 300, [255, 255], [0, 255], [50, 150, 250, 151])).unwrap();
        assert!((300..500).all(|x| (0..12).any(|y| cells[x + y * width])), "a hairline keeps whole along its length");
        // One flat colour is no shape.
        assert!(picture_mask(50, 50, &vec![[128, 255]; 2500]).is_err());
    }

    #[test]
    fn a_picture_file_becomes_a_stamp_and_swaps_inside_out() {
        let folder = std::env::temp_dir().join(format!("sculpt-stamp-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Maker Mark.png");
        // A dark ring on white, off to one side.
        let picture = image::GrayImage::from_fn(240, 160, |x, y| {
            let d = ((x as f32 - 100.0).powi(2) + (y as f32 - 80.0).powi(2)).sqrt();
            image::Luma([if (30.0..60.0).contains(&d) { 10 } else { 250 }])
        });
        picture.save(&path).unwrap();
        let stamp = picture_stamp(&path).unwrap();
        assert_eq!(source(&stamp), Some(Source::Picture { name: "Maker Mark".to_owned(), swapped: false }));
        // Cut down to the ring, 120 dots across: each made two, four cells to each of those, and the margin.
        assert!((stamp.size().0 as i32 - 968).abs() <= 16 && stamp.size().0 == stamp.size().1, "{:?}", stamp.size());
        // Its middle is the ring's hole, its side the ring.
        assert!(stamp.distance(glam::Vec2::ZERO) > 0.0 && stamp.distance(glam::Vec2::new(0.75, 0.0)) < 0.0);
        let other = swapped(&stamp).unwrap();
        assert_eq!(source(&other), Some(Source::Picture { name: "Maker Mark".to_owned(), swapped: true }));
        assert!(other.distance(glam::Vec2::ZERO) < 0.0 && other.distance(glam::Vec2::new(0.75, 0.0)) > 0.0);
        let back = swapped(&other).unwrap();
        assert_eq!(source(&back), source(&stamp));
        for turn in 0..40 {
            let p = glam::Vec2::from_angle(turn as f32 * 0.7) * (0.1 + 0.02 * turn as f32);
            assert!((back.distance(p) - stamp.distance(p)).abs() < 0.01, "and back again, at {p}");
        }
        assert!(swapped(&text_stamp("A", PLAIN).unwrap()).is_err());
        // Not a picture, and not there.
        let wrong = folder.join("words.png");
        std::fs::write(&wrong, b"these are words").unwrap();
        assert!(picture_stamp(&wrong).unwrap_err().contains("PNG"));
        assert!(picture_stamp(&folder.join("none.png")).unwrap_err().contains("found"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_stamps_shape_is_as_wide_for_its_depth_as_its_picture() {
        let wide = text_stamp("Abracadabra", PLAIN).unwrap();
        let half = unit_half(&wide);
        assert!(half.x == 1.0 && (half.x / half.z - wide.aspect()).abs() < 1e-3 && (half.y - 0.3 * half.z).abs() < 1e-6);
        let mut piece = Piece::new(Kind::Stamp);
        put_on(&mut piece, &wide, 2.0);
        assert_eq!((piece.sculpt, piece.half), (wide.key(), half * 2.0));
        // The build keeps the stamps its pieces use, and no others.
        let mut build = Build { pieces: vec![piece], ..Build::default() };
        keep(&mut build, &wide);
        keep(&mut build, &wide);
        assert_eq!(build.stamps.len(), 1);
        let other = text_stamp("Other", PLAIN).unwrap();
        build.pieces[0].sculpt = other.key();
        keep(&mut build, &other);
        assert_eq!(build.stamps.iter().map(|s| s.key()).collect::<Vec<_>>(), vec![other.key()]);
    }

    /// How long words and a picture take to become a stamp: `cargo test -p sculpt-shapes --release -- --ignored times_ --nocapture`.
    #[test]
    #[ignore]
    fn times_words_and_a_picture_becoming_stamps() {
        let font = fonts()[0];
        text_stamp("warm up", font).unwrap();
        for words in ["Golem", "Golem Sculpt 42", "The quick brown fox jumps over the lazy dog, twice over"] {
            let mut best = f64::MAX;
            for round in 0..5 {
                let start = std::time::Instant::now();
                let stamp = text_stamp(&format!("{words}{round}"), font).unwrap();
                best = best.min(start.elapsed().as_secs_f64() * 1e3);
                std::hint::black_box(stamp);
            }
            println!("{:>60}: {best:6.2} ms", words);
        }
        let pixels: Vec<[u8; 2]> = (0..480 * 480).map(|at| if ((at % 480) as f32 - 240.0).hypot((at / 480) as f32 - 240.0) < 230.0 { [10, 255] } else { [245, 255] }).collect();
        let start = std::time::Instant::now();
        let (width, height, cells) = picture_mask(480, 480, &pixels).unwrap();
        let masked = start.elapsed().as_secs_f64() * 1e3;
        let stamp = Stamp::from_mask(width, height, cells, "timing").unwrap();
        println!("{:>60}: {masked:6.2} ms to find the shape, {:6.2} ms in all", "a picture 480 dots square", start.elapsed().as_secs_f64() * 1e3);
        std::hint::black_box(stamp);
    }
}
