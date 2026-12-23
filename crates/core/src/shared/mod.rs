//! What every contract is written in.
#[macro_use]
mod macros;
mod call_token;
mod file_argument;
mod paged;
mod product_provider;
mod unsupported;

pub use call_token::*;
pub use file_argument::*;
pub use paged::*;
pub use product_provider::*;
pub use unsupported::*;
