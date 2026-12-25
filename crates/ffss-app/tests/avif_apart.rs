//! A damaged AVIF file, read by a second ffss: the decoder ends the whole
//! program over some, and that must not be the one with the window.

use ffss_core::preview::{self, Preview};

#[test]
fn a_damaged_avif_file_does_not_end_the_program() {
    preview::avif::apart_by(env!("CARGO_BIN_EXE_ffss-app").into());
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ffss-core/tests/pictures/alpha.avif");
    // A whole one reads as it does in the program itself.
    let Preview::Image(picture) = preview::read(&sample).unwrap() else {
        panic!("a picture");
    };
    assert_eq!(
        picture.rgba.len() as u32,
        picture.width * picture.height * 4
    );
    let whole = std::fs::read(&sample).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("damaged.avif");
    for at in 505..525 {
        for flip in [0x01, 0x55, 0xff] {
            let mut bytes = whole.clone();
            bytes[at] ^= flip;
            std::fs::write(&path, &bytes).unwrap();
            // A picture, or the bytes it is.
            preview::read(&path).unwrap();
        }
    }
}
