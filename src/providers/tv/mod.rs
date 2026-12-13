pub mod models;
pub mod parser;

pub use models::Channel;
pub use parser::{M3UParser, parse_m3u_content};
