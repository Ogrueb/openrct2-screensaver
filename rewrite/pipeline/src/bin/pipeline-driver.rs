#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("pipeline", |_| Err(rctcall::Failure::Unsupported))
}
