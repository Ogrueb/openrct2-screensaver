#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("textkit", |_| Err(rctcall::Failure::Unsupported))
}
