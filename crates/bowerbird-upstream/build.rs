//! Compiles `proto/title.proto` into prost types with `protox`, so no build needs `protoc`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto/title.proto");
    let files = protox::compile(["title.proto"], ["proto"])?;
    prost_build::Config::new().compile_fds(files)?;
    Ok(())
}
