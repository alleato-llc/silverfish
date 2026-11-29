//! A sample photograph for the README and the landing page's screenshots,
//! drawn here so no third-party image is ever captured: a lake at dusk,
//! deterministic, as a JPEG with no metadata.
//!
//! ```sh
//! cargo run -p silverfish-fixtures --example sample -- target/sample/lake.jpg
//! ```
//!
//! `scripts/screenshots.sh` gives it metadata with the `silverfish` CLI.

use image::{ImageFormat, Rgb, RgbImage};

fn main() {
    let out = std::env::args().nth(1).expect("usage: sample OUT.jpg");
    let (w, h) = (1600u32, 1066u32);
    let horizon = h as f32 * 0.58;
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        let t = t.clamp(0.0, 1.0);
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let sky_top = [38.0, 42.0, 92.0];
    let sky_low = [246.0, 160.0, 110.0];
    let sun = (w as f32 * 0.66, horizon - 70.0, 64.0);
    let img = RgbImage::from_fn(w, h, |x, y| {
        let (xf, yf) = (x as f32, y as f32);
        // Hills: two ridges drawn as sine curves.
        let ridge = |phase: f32, height: f32, freq: f32| {
            horizon
                - height
                - (xf * freq + phase).sin() * height * 0.35
                - (xf * freq * 2.7).sin() * height * 0.12
        };
        let far = ridge(0.4, 70.0, 0.004);
        let near = ridge(2.0, 38.0, 0.007);
        let c = if yf < horizon {
            let mut c = mix(sky_top, sky_low, yf / horizon);
            let d = ((xf - sun.0).powi(2) + (yf - sun.1).powi(2)).sqrt();
            if d < sun.2 {
                c = [255.0, 226.0, 170.0];
            } else {
                c = mix([255.0, 214.0, 150.0], c, (d - sun.2) / 260.0);
            }
            if yf > far {
                c = mix([86.0, 74.0, 112.0], c, 0.15);
            }
            if yf > near {
                c = [48.0, 44.0, 70.0];
            }
            c
        } else {
            // The lake: the sky mirrored and darkened, with a sun path.
            let my = 2.0 * horizon - yf;
            let mut c = mix(sky_top, sky_low, my / horizon);
            c = mix(
                c,
                [20.0, 24.0, 52.0],
                (yf - horizon) / (h as f32 - horizon) * 0.8,
            );
            let path = (-(xf - sun.0).powi(2) / 900.0).exp() * ((yf * 0.9).sin() * 0.5 + 0.5);
            mix(c, [255.0, 210.0, 150.0], path * 0.6)
        };
        Rgb([c[0] as u8, c[1] as u8, c[2] as u8])
    });
    if let Some(dir) = std::path::Path::new(&out).parent() {
        std::fs::create_dir_all(dir).expect("creating the folder");
    }
    img.save_with_format(&out, ImageFormat::Jpeg)
        .expect("writing the sample");
    println!("{out}");
}
