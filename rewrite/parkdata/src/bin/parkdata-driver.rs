#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("parkdata", |_| Err(rctcall::Failure::Unsupported))
}
