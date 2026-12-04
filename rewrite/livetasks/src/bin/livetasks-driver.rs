#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("livetasks", |_| Err(rctcall::Failure::Unsupported))
}
