//! Picking directions of an HDRI by how bright it is there, for the path
//! tracer (path.wgsl's `pt_env_pick`): a sun, a window or a studio panel is
//! then aimed at from every surface, lights it from where it is and casts
//! its own shadow, as a preset's lights do. Without this a matte surface
//! only meets the picture's lights by chance, and they were smoothed into an
//! even glow instead (the nine ambient terms).
//!
//! The table is made once a picture is loaded, from a level of it about 512
//! wide. Each of that level's texels is a cell, weighed by its brightness
//! and by how much of the sky it covers (rows shrink toward the poles). The
//! table is a texture one wider and one taller than the level:
//!
//! - row `y`, column `x` (red): how likely a pick in row `y` falls left of
//!   cell `x`, from 0 at the left to 1 at column `width`;
//! - the same texel's green: how dense the picks are in cell (`x`, `y`),
//!   against picks spread evenly over the picture (which would be 1);
//! - the last row, column `y` (red): how likely a pick falls above row `y`.
//!
//! The shader finds a row and then a column by halving, which keeps the
//! picks as evenly spread as the numbers they are made from.

/// The widest level the table is made from.
pub const WIDEST: usize = 512;
/// The least any cell weighs, against the average cell: a dark part of the
/// picture is still picked now and then, so nothing is ever left out.
const LEAST: f64 = 0.02;

/// The table for a level of `width` by `height` texels (`pixels` RGBA, row
/// by row from the top): `(width + 1) * (height + 1)` texels of two floats.
pub fn table(width: usize, height: usize, pixels: &[f32]) -> Vec<[f32; 2]> {
    let (w, h) = (width.max(1), height.max(1));
    let mut weights = vec![0.0f64; w * h];
    for y in 0..h {
        // How much of the sky a texel of this row covers.
        let covers = (std::f64::consts::PI * (y as f64 + 0.5) / h as f64).sin();
        for x in 0..w {
            let px = pixels.get((y * w + x) * 4..(y * w + x) * 4 + 3);
            let light = px.map_or(0.0, |p| {
                let l = 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
                if l.is_finite() { l.max(0.0) } else { 0.0 }
            });
            weights[y * w + x] = light * covers;
        }
    }
    // The floor every cell gets, by what it covers; a black picture is
    // picked evenly.
    let total: f64 = weights.iter().sum();
    let covered: f64 = (0..h).map(|y| (std::f64::consts::PI * (y as f64 + 0.5) / h as f64).sin()).sum::<f64>() * w as f64;
    let floor = if total > 0.0 { LEAST * total / covered } else { 1.0 };
    for y in 0..h {
        let covers = (std::f64::consts::PI * (y as f64 + 0.5) / h as f64).sin();
        for weight in &mut weights[y * w..(y + 1) * w] {
            *weight += floor * covers.max(1e-6);
        }
    }
    let total: f64 = weights.iter().sum();

    let mut out = vec![[0.0f32; 2]; (w + 1) * (h + 1)];
    let mut above = 0.0f64;
    for y in 0..h {
        let row = &weights[y * w..(y + 1) * w];
        let in_row: f64 = row.iter().sum();
        let mut left = 0.0f64;
        for x in 0..w {
            let density = row[x] / total * (w * h) as f64;
            out[y * (w + 1) + x] = [(left / in_row) as f32, density as f32];
            left += row[x];
        }
        out[y * (w + 1) + w] = [1.0, 0.0];
        // The last row holds the rows' own table, along its columns.
        out[h * (w + 1) + y.min(w)][0] = (above / total) as f32;
        above += in_row;
    }
    out[h * (w + 1) + h.min(w)][0] = 1.0;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, at: (usize, usize), bright: f32) -> Vec<f32> {
        let mut pixels = vec![0.1f32; w * h * 4];
        let i = (at.1 * w + at.0) * 4;
        pixels[i..i + 3].fill(bright);
        pixels
    }

    /// The cell a pair of numbers picks, found as the shader finds it.
    fn pick(table: &[[f32; 2]], w: usize, h: usize, u: (f32, f32)) -> (usize, usize) {
        let find = |at: &dyn Fn(usize) -> f32, most: usize, u: f32| {
            let (mut lo, mut hi) = (0, most);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if at(mid) <= u { lo = mid } else { hi = mid }
            }
            lo
        };
        let y = find(&|y| table[h * (w + 1) + y][0], h, u.1);
        let x = find(&|x| table[y * (w + 1) + x][0], w, u.0);
        (x, y)
    }

    #[test]
    fn the_tables_run_from_nought_to_one_and_never_fall() {
        let (w, h) = (64, 32);
        let t = table(w, h, &picture(w, h, (10, 8), 500.0));
        for y in 0..h {
            let row: Vec<f32> = (0..=w).map(|x| t[y * (w + 1) + x][0]).collect();
            assert_eq!((row[0], row[w]), (0.0, 1.0), "row {y}");
            assert!(row.windows(2).all(|p| p[1] >= p[0]), "row {y} falls");
        }
        let rows: Vec<f32> = (0..=h).map(|y| t[h * (w + 1) + y][0]).collect();
        assert_eq!((rows[0], rows[h]), (0.0, 1.0));
        assert!(rows.windows(2).all(|p| p[1] > p[0]), "every row can be picked");
    }

    #[test]
    fn a_small_bright_light_takes_most_of_the_picks() {
        let (w, h) = (64, 32);
        let sun = (40, 10);
        let t = table(w, h, &picture(w, h, sun, 20_000.0));
        let (mut hits, mut all) = (0, 0);
        for i in 0..64 {
            for j in 0..64 {
                all += 1;
                hits += (pick(&t, w, h, ((i as f32 + 0.5) / 64.0, (j as f32 + 0.5) / 64.0)) == sun) as u32;
            }
        }
        assert!(hits as f32 > 0.9 * all as f32, "{hits} of {all} picks met the sun");
        // Its cell is as dense as its share of the picks says.
        let density = t[sun.1 * (w + 1) + sun.0][1];
        assert!((density / (w * h) as f32 - hits as f32 / all as f32).abs() < 0.02, "density {density}");
    }

    #[test]
    fn the_densities_average_to_one_and_no_cell_is_left_out() {
        let (w, h) = (32, 16);
        for pixels in [picture(w, h, (3, 3), 50.0), vec![0.0; w * h * 4]] {
            let t = table(w, h, &pixels);
            let mut sum = 0.0;
            for y in 0..h {
                for x in 0..w {
                    let d = t[y * (w + 1) + x][1];
                    assert!(d > 0.0, "cell {x},{y} is never picked");
                    sum += d;
                }
            }
            assert!((sum / (w * h) as f32 - 1.0).abs() < 1e-3, "{sum}");
        }
    }
}
