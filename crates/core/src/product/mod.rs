//! A product's declaration, ie `<Gmail account=$entity:office/>`, and what it
//! lands on its own entity.
mod product_landing;
mod product_mount;
mod product_tag;
mod verb_set;

pub(crate) use product_landing::*;
pub use product_mount::*;
pub use product_tag::*;
