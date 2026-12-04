#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("icons", |_| Err(rctcall::Failure::Unsupported))
}
