//! What Google's editors share, Docs and Slides: a document read into what each
//! writes, what each holds as Markdown, and the files Drive keeps of them.
mod draft;
mod drive;
#[cfg(test)]
pub(crate) mod mock;
mod placed_text;
mod replacement;
mod text_node;
mod text_style;
mod tries;
pub(crate) use draft::*;
pub(crate) use drive::*;
pub(crate) use placed_text::*;
pub use replacement::*;
pub(crate) use text_node::*;
pub(crate) use text_style::*;
pub(crate) use tries::*;
