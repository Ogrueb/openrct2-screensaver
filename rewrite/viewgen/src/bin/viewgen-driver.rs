#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("viewgen", |_| Err(rctcall::Failure::Unsupported))
}
