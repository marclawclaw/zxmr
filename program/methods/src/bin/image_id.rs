//! Print the bridge guest's image id, as hex of its eight little-endian
//! words (as LEZ's program loader and the smoke print it).

fn main() {
    let id: String = zxmr_methods::ZXMR_ID.iter().flat_map(|w| w.to_le_bytes()).map(|b| format!("{b:02x}")).collect();
    println!("{id}");
}
