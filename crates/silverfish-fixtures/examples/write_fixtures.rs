//! Write every fixture to a directory, to look at with `silverfish show` or
//! any other tool: `cargo run -p silverfish-fixtures --example write_fixtures -- DIR`.

use silverfish_fixtures::{plain, tiled_tiff, with_exif, Kind, Order};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("usage: write_fixtures DIR"));
    std::fs::create_dir_all(&dir).expect("creating the directory");
    for kind in Kind::ALL {
        let ext = match kind {
            Kind::Jpeg => "jpg",
            Kind::Png => "png",
            Kind::WebP => "webp",
            Kind::Tiff => "tiff",
        };
        for (name, bytes) in [
            (format!("exif-le.{ext}"), with_exif(kind, Order::Little)),
            (format!("exif-be.{ext}"), with_exif(kind, Order::Big)),
            (format!("plain.{ext}"), plain(kind)),
        ] {
            std::fs::write(dir.join(&name), bytes).expect("writing a fixture");
            println!("{}", dir.join(name).display());
        }
    }
    for (name, order) in [
        ("tiled-le.tiff", Order::Little),
        ("tiled-be.tiff", Order::Big),
    ] {
        std::fs::write(dir.join(name), tiled_tiff(order)).expect("writing a fixture");
        println!("{}", dir.join(name).display());
    }
}
