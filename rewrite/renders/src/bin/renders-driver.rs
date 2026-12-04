#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("renders", |_| Err(rctcall::Failure::Unsupported))
}
