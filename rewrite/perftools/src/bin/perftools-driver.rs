#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("perftools", |_| Err(rctcall::Failure::Unsupported))
}
