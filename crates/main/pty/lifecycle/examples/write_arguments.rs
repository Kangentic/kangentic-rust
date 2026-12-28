//! Stands in for an agent in `tests/typed_launch_round_trip.rs`: writes the arguments it got to a file, as
//! JSON, and ends.

fn main() -> std::io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let file = std::env::var("ARGUMENTS_FILE").map_err(std::io::Error::other)?;
    std::fs::write(file, serde_json::to_vec(&arguments)?)
}
