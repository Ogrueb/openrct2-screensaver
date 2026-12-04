#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("routes", |_| Err(rctcall::Failure::Unsupported))
}
