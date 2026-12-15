pub trait ServerConfiguration {
    fn is_proxy_online_mode(&self) -> bool;
    fn is_proxy_enabled(&self) -> bool;
}
