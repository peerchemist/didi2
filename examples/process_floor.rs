//! Pure Rust/std process: no UI or audio library is referenced.
fn main() {
    std::thread::sleep(std::time::Duration::from_secs(60));
}
