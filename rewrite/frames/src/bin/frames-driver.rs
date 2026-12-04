#![forbid(unsafe_code)]
fn main() -> std::io::Result<()> {
    rctcall::serve("frames", |_| Err(rctcall::Failure::Unsupported))
}
