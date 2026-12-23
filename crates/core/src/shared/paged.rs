//! [`Reply`], what every provider method answers, and [`Paged`] listings.
use beet::exports::futures_lite::Stream;
use beet::exports::futures_lite::stream;
use beet::prelude::*;
use std::collections::VecDeque;

/// What every provider method answers.
pub type Reply<T = ()> = SendBoxedFuture<Result<T>>;

/// One page of results. An empty page with a `next` is not the last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paged<T> {
	pub items: Vec<T>,
	pub next: Option<PageCursor>,
}

impl<T> Paged<T> {
	/// The only page there is.
	pub fn whole(items: Vec<T>) -> Self { Self { items, next: None } }

	/// This page, each item through `func`.
	pub fn map<O>(self, func: impl FnMut(T) -> O) -> Paged<O> {
		Paged {
			items: self.items.into_iter().map(func).collect(),
			next: self.next,
		}
	}

	/// This page, each item through `func`, or the first error of one.
	pub fn try_map<O>(
		self,
		func: impl FnMut(T) -> Result<O>,
	) -> Result<Paged<O>> {
		Paged {
			items: self.items.into_iter().map(func).collect::<Result<_>>()?,
			next: self.next,
		}
		.xok()
	}

	/// Every item, `ask` called until no `next` is named. Ends after the first
	/// error.
	pub fn stream<F>(ask: F) -> impl Stream<Item = Result<T>>
	where
		F: Fn(Option<PageCursor>) -> Reply<Paged<T>>,
	{
		/// What to ask for next.
		enum Next {
			First,
			At(PageCursor),
			Done,
		}
		stream::unfold(
			(ask, VecDeque::new(), Next::First),
			|(ask, mut items, mut next)| async move {
				loop {
					if let Some(item) = items.pop_front() {
						return Some((Ok(item), (ask, items, next)));
					}
					let cursor = match next {
						Next::First => None,
						Next::At(cursor) => Some(cursor),
						Next::Done => return None,
					};
					match ask(cursor).await {
						Ok(page) => {
							items = page.items.into();
							next = match page.next {
								Some(cursor) => Next::At(cursor),
								None => Next::Done,
							};
						}
						Err(err) => {
							return Some((Err(err), (ask, items, Next::Done)));
						}
					}
				}
			},
		)
	}
}

/// Where a listing continues: a token, a url, a number or a last id, as the
/// vendor pages. Lapses in minutes, so never stored.
#[derive(
	Debug, Clone, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub struct PageCursor(SmolStr);

impl PageCursor {
	/// The vendor's own words for where to go on.
	pub fn new(cursor: impl Into<SmolStr>) -> Self { Self(cursor.into()) }
	pub fn as_str(&self) -> &str { &self.0 }
}

#[cfg(test)]
mod test {
	use super::*;
	use beet::exports::futures_lite::StreamExt;

	/// An empty page in the middle does not end the listing.
	#[beet::test]
	async fn streams_past_an_empty_page() {
		let ask = |cursor: Option<PageCursor>| -> Reply<Paged<u32>> {
			let page = match cursor.as_ref().map(PageCursor::as_str) {
				None => Paged {
					items: vec![1, 2],
					next: Some(PageCursor::new("b")),
				},
				Some("b") => Paged {
					items: vec![],
					next: Some(PageCursor::new("c")),
				},
				_ => Paged::whole(vec![3]),
			};
			Box::pin(async move { Ok(page) })
		};
		let mut stream = Box::pin(Paged::stream(ask));
		let mut items = Vec::new();
		while let Some(item) = stream.next().await {
			items.push(item.unwrap());
		}
		items.xpect_eq(vec![1, 2, 3]);
	}
}
