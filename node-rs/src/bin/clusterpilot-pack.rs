#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    clusterpilot_node::operator::pack(&std::env::args().skip(1).collect::<Vec<_>>())
}
