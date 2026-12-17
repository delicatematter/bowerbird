/// Where the relay's few log lines go. Lines never hold a key, an address or a query.
pub trait Log: Send + Sync + 'static {
    fn line(&self, text: &str);
}

pub struct Stderr;

impl Log for Stderr {
    fn line(&self, text: &str) {
        eprintln!("{text}");
    }
}
