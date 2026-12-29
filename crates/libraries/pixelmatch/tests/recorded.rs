//! Compared with `pixelmatch` 8.0.0, called as the Diff mode calls it.

use kangentic_pixelmatch::{Pair, Pixel, PixelMatch};

fn pixels(hex: &str) -> Vec<Pixel> {
    let bytes: Vec<u8> = hex
        .as_bytes()
        .chunks(2)
        .map(|two| {
            let two = str::from_utf8(two).expect("a hex text");
            u8::from_str_radix(two, 16).expect("a hex text")
        })
        .collect();
    bytes.as_chunks().0.to_vec()
}

/// One `PixelMatch` goes through all pictures, so a color it kept from another one is used too.
#[test]
fn marks_the_pixels_that_the_library_marks() {
    let mut matches = PixelMatch::default();
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "changed") {
        let [first, second] = [0, 1].map(|index| pixels(&case.argument::<String>(index)));
        let [width, height]: [usize; 2] = [2, 3].map(|index| case.argument(index));
        let left_out: Vec<usize> = case.argument(4);
        let pair = Pair {
            first: &first,
            second: &second,
            width,
            height,
        };
        let mut found = Vec::new();
        for row in 0..height {
            let is_compared = |column| !left_out.contains(&(row * width + column));
            matches.row(pair, row, is_compared, |place| found.push(place));
        }
        case.assert_returns(&found);
    }
}
