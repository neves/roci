pub mod federation;
pub mod http;
pub mod keys;
pub mod regions;
pub mod routing;
pub mod session;
pub mod signing;
pub mod token;
pub mod url;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
