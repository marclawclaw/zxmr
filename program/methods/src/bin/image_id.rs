//! Print a guest's image id, as hex of its eight little-endian words (as
//! LEZ's program loader and the smoke print it): the bridge's, or with
//! `feed` the manual price feed's.

fn main() {
    let words = match std::env::args().nth(1).as_deref() {
        None | Some("zxmr") => zxmr_methods::ZXMR_ID,
        Some("feed") => zxmr_methods::FEED_ID,
        Some(other) => {
            eprintln!("usage: image_id [zxmr|feed] (not {other:?})");
            std::process::exit(2);
        }
    };
    let id: String = words.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect();
    println!("{id}");
}
