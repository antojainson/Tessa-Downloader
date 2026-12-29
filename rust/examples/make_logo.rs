//! Draws the Tessa Downloader logo:
//!     cargo run --release --example make_logo
//! Writes into assets/ and extension/, or into the folder given as an argument.

use std::path::PathBuf;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::{FilterType, resize};
use image::{ExtendedColorType, Rgba, Rgba32FImage, RgbaImage};

const SIZE: u32 = 256;
/// Drawn this many times larger, then shrunk, so the edges are smooth.
const SCALE: u32 = 4;
const GREEN: [f32; 4] = [126.0, 186.0, 58.0, 255.0];

/// A shape is a test for whether a point, in logo units, is inside it.
type Shape = Box<dyn Fn(f32, f32) -> bool>;

fn triangle(points: [(f32, f32); 3]) -> Shape {
    Box::new(move |x, y| {
        let side = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
        let [a, b, c] = points;
        let turns = [side(a, b), side(b, c), side(c, a)];
        turns.iter().all(|&t| t >= 0.0) || turns.iter().all(|&t| t <= 0.0)
    })
}

/// Changes every pixel, given where it is in logo units.
fn each(canvas: &mut Rgba32FImage, paint: impl Fn(f32, f32, [f32; 4]) -> [f32; 4]) {
    for (x, y, pixel) in canvas.enumerate_pixels_mut() {
        let at = |v: u32| (v as f32 + 0.5) / SCALE as f32;
        pixel.0 = paint(at(x), at(y), pixel.0);
    }
}

/// A straight-sided area, given by its corners.
fn area(corners: &'static [(f32, f32)]) -> Shape {
    Box::new(move |x, y| {
        // Inside if a line to the right crosses the edge an odd number of times.
        let mut inside = false;
        let mut last = corners[corners.len() - 1];
        for &next in corners {
            if (next.1 > y) != (last.1 > y)
                && x < next.0 + (y - next.1) / (last.1 - next.1) * (last.0 - next.0)
            {
                inside = !inside;
            }
            last = next;
        }
        inside
    })
}

/// The Earth: its middle, how far it reaches and how thick its edge is.
const GLOBE: (f32, f32, f32) = (128.0, 136.0, 106.0);
const EDGE: f32 = 8.0;
/// The clear strip that keeps the arrow apart from the globe.
const GAP: f32 = 8.0;

/// Simple shapes of land, drawn for this logo, on a globe reaching from -1 to 1.
const LAND: [&[(f32, f32)]; 5] = [
    // North America.
    &[(-0.80, -0.52), (-0.60, -0.72), (-0.36, -0.82), (-0.14, -0.78), (-0.02, -0.66), (0.12, -0.62),
      (0.06, -0.50), (-0.08, -0.52), (-0.10, -0.40), (0.04, -0.34), (0.16, -0.42), (0.24, -0.30),
      (0.10, -0.18), (0.02, -0.04), (-0.06, 0.08), (-0.10, -0.02), (-0.24, 0.00), (-0.20, 0.10),
      (-0.06, 0.20), (-0.16, 0.20), (-0.32, 0.06), (-0.46, -0.04), (-0.56, -0.20), (-0.60, -0.38)],
    // South America.
    &[(-0.06, 0.20), (0.10, 0.14), (0.28, 0.20), (0.44, 0.30), (0.62, 0.38), (0.56, 0.56),
      (0.40, 0.66), (0.30, 0.82), (0.18, 0.94), (0.14, 0.72), (0.10, 0.56), (-0.04, 0.40)],
    // Greenland.
    &[(0.00, -0.90), (0.24, -0.96), (0.42, -0.86), (0.30, -0.70), (0.16, -0.68), (0.10, -0.80)],
    // Europe, at the right edge.
    &[(0.62, -0.72), (0.80, -0.56), (0.90, -0.38), (0.76, -0.36), (0.66, -0.46), (0.70, -0.56),
      (0.56, -0.62)],
    // Africa, at the right edge.
    &[(0.80, -0.14), (0.98, -0.18), (1.00, 0.10), (0.94, 0.28), (0.86, 0.14), (0.72, 0.04),
      (0.72, -0.08)],
];

/// The globe: a green edge and green land, with clear water.
fn earth() -> Shape {
    let (cx, cy, reach) = GLOBE;
    let land: Vec<Shape> = LAND.iter().map(|corners| area(corners)).collect();
    Box::new(move |x, y| {
        let out = (x - cx).hypot(y - cy);
        out <= reach
            && (out >= reach - EDGE
                || land.iter().any(|shape| shape((x - cx) / reach, (y - cy) / reach)))
    })
}

/// An arrow from above the globe, down its right side and back across to the left.
fn mark() -> [Shape; 2] {
    let (cx, cy, reach) = GLOBE;
    // Two curves joined end to end.
    let curves = [
        [(0.17, -1.12), (0.75, -1.02), (0.98, -0.60), (0.97, -0.15)],
        [(0.97, -0.15), (0.96, 0.14), (0.45, 0.45), (-0.14, 0.52)],
    ]
    .map(|curve| curve.map(|(u, v): (f32, f32)| (cx + u * reach, cy + v * reach)));
    let (thin, thick) = (4.0, 13.0);
    // Round dots along the curves, growing from the tail to the head.
    let dots: Vec<(f32, f32, f32)> = (0..=400)
        .map(|step| {
            let along = step as f32 / 400.0;
            let index = usize::from(along > 0.5);
            let curve = curves[index];
            let t = along * 2.0 - index as f32;
            let s = 1.0 - t;
            let part = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            let x = (0..4).map(|i| part[i] * curve[i].0).sum();
            let y = (0..4).map(|i| part[i] * curve[i].1).sum();
            (x, y, thin + (thick - thin) * along)
        })
        .collect();
    let tail: Shape =
        Box::new(move |x, y| dots.iter().any(|&(px, py, half)| (x - px).hypot(y - py) <= half));
    // The head carries on the way the curve was going.
    let (from, base) = (curves[1][2], curves[1][3]);
    let length = (base.0 - from.0).hypot(base.1 - from.1);
    let (ax, ay) = ((base.0 - from.0) / length, (base.1 - from.1) / length);
    let (wide, long) = (34.0, 48.0);
    let head = triangle([
        (base.0 - ay * wide, base.1 + ax * wide),
        (base.0 + ay * wide, base.1 - ax * wide),
        (base.0 + ax * long, base.1 + ay * long),
    ]);
    [tail, head]
}

fn draw() -> RgbaImage {
    let mut canvas = Rgba32FImage::new(SIZE * SCALE, SIZE * SCALE);
    let globe = earth();
    let arrow = mark();
    let on_arrow = |x: f32, y: f32| arrow.iter().any(|shape| shape(x, y));
    let near_arrow = |x: f32, y: f32| {
        (0..16).any(|turn| {
            let (sin, cos) = (turn as f32 / 16.0 * std::f32::consts::TAU).sin_cos();
            on_arrow(x + GAP * cos, y + GAP * sin)
        })
    };
    each(&mut canvas, |x, y, pixel| {
        if on_arrow(x, y) || (globe(x, y) && !near_arrow(x, y)) { GREEN } else { pixel }
    });
    shrink(&canvas, SIZE)
}

/// Shrinks with colours weighted by how solid they are, to avoid dark edges.
fn shrink(canvas: &Rgba32FImage, side: u32) -> RgbaImage {
    let weighted = Rgba32FImage::from_fn(canvas.width(), canvas.height(), |x, y| {
        let [r, g, b, a] = canvas.get_pixel(x, y).0;
        let a = a / 255.0;
        Rgba([r / 255.0 * a, g / 255.0 * a, b / 255.0 * a, a])
    });
    let small = resize(&weighted, side, side, FilterType::Lanczos3);
    RgbaImage::from_fn(side, side, |x, y| {
        let [r, g, b, a] = small.get_pixel(x, y).0;
        let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        let plain = |v: f32| if a > 0.0 { byte(v / a) } else { 0 };
        Rgba([plain(r), plain(g), plain(b), byte(a)])
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let (assets, extension) = match std::env::args().nth(1) {
        Some(folder) => (PathBuf::from(&folder), PathBuf::from(folder)),
        None => (project.join("assets"), project.join("extension")),
    };
    let logo = draw();
    logo.save(assets.join("logo.png"))?;
    // Raw pixels, so the app needs no image decoder.
    std::fs::write(assets.join("logo.rgba"), logo.as_raw())?;
    let small = |side| resize(&logo, side, side, FilterType::Lanczos3);
    small(128).save(extension.join("icon.png"))?;
    let frames: Result<Vec<_>, _> = [16, 24, 32, 48, 64, 128, 256]
        .map(|side| IcoFrame::as_png(small(side).as_raw(), side, side, ExtendedColorType::Rgba8))
        .into_iter()
        .collect();
    IcoEncoder::new(std::fs::File::create(assets.join("logo.ico"))?).encode_images(&frames?)?;
    Ok(())
}
