#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("imports", |_| Err(rctcall::Failure::Unsupported))
}
