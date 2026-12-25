//! Each act of [`GoogleSlidesApi`], done once for each token.
use super::api::*;
use super::draft::*;
use super::product::*;
use super::verbs::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

impl GoogleSlidesApi {
	/// The api of the product nearest `caller`, and the receipts of its acts.
	pub async fn with_receipts(
		caller: &AsyncEntity,
	) -> Result<(Self, CallReceipts)> {
		let api = ProductMount::own_of::<Self>(caller).await?;
		let receipts = CallReceipts::nearest(
			caller.clone(),
			GoogleSlides::ID,
			api.account.name(),
		);
		(api, receipts).xok()
	}

	/// The token of an act, minted where none is given.
	pub fn token(given: Option<SmolStr>) -> CallToken {
		given.map_or_else(CallToken::mint, CallToken::new)
	}

	/// [`create`](Self::create).
	pub fn create_once(
		&self,
		receipts: &CallReceipts,
		title: String,
		drafts: Vec<SlideDraft>,
		token: CallToken,
	) -> Reply<GoogleSlidesWritten> {
		let (api, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_slides/create",
			token,
			(title.clone(), drafts.clone()),
			move |token| {
				Box::pin(
					async move { api.create(&title, &drafts, &token).await },
				)
			},
			GoogleSlidesWritten::ids,
			move |ids| Box::pin(async move { reader.written(ids).await }),
		)
	}

	/// [`copy`](Self::copy).
	pub fn copy_once(
		&self,
		receipts: &CallReceipts,
		presentation: GoogleSlidesId,
		title: SmolStr,
		token: CallToken,
	) -> Reply<GoogleSlidesWritten> {
		let (api, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_slides/copy",
			token,
			(presentation.clone(), title.clone()),
			move |_| {
				Box::pin(async move { api.copy(&presentation, &title).await })
			},
			GoogleSlidesWritten::ids,
			move |ids| Box::pin(async move { reader.written(ids).await }),
		)
	}

	/// [`add`](Self::add).
	pub fn add_once(
		&self,
		receipts: &CallReceipts,
		presentation: GoogleSlidesId,
		place: SlidesPlace,
		drafts: Vec<SlideDraft>,
		token: CallToken,
	) -> Reply<GoogleSlidesWritten> {
		let (api, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_slides/add",
			token,
			(presentation.clone(), place.clone(), drafts.clone()),
			move |token| {
				Box::pin(async move {
					api.add(&presentation, &place, &drafts, &token).await
				})
			},
			GoogleSlidesWritten::ids,
			move |ids| Box::pin(async move { reader.written(ids).await }),
		)
	}

	/// [`write_notes`](Self::write_notes) of one slide.
	pub fn notes_once(
		&self,
		receipts: &CallReceipts,
		presentation: GoogleSlidesId,
		slide: SmolStr,
		text: String,
		revision: Option<SmolStr>,
		token: CallToken,
	) -> Reply<GoogleSlidesWritten> {
		let (api, reader) = (self.clone(), self.clone());
		CallReceipts::once(
			Some(receipts),
			"google_slides/notes",
			token,
			(
				presentation.clone(),
				slide.clone(),
				text.clone(),
				revision.clone(),
			),
			move |_| {
				Box::pin(async move {
					let notes = [(slide.clone(), text)];
					let (title, revision) = api
						.write_notes(&presentation, revision.as_deref(), &notes)
						.await?;
					GoogleSlidesWritten {
						url: presentation.url(),
						id: presentation,
						title,
						revision,
						slides: vec![slide],
					}
					.xok()
				})
			},
			GoogleSlidesWritten::ids,
			move |ids| Box::pin(async move { reader.written(ids).await }),
		)
	}

	/// [`replace`](Self::replace).
	pub fn replace_once(
		&self,
		receipts: &CallReceipts,
		presentation: GoogleSlidesId,
		input: GoogleSlidesReplaceInput,
		token: CallToken,
	) -> Reply<GoogleSlidesReplaced> {
		let (api, reader) = (self.clone(), self.clone());
		let input = GoogleSlidesReplaceInput {
			token: None,
			..input
		};
		CallReceipts::once(
			Some(receipts),
			"google_slides/replace",
			token,
			(presentation.clone(), input.clone()),
			move |_| {
				Box::pin(
					async move { api.replace(&presentation, &input).await },
				)
			},
			|made| {
				[
					made.id.as_str().into(),
					made.revision.clone().unwrap_or_default(),
				]
				.into_iter()
				.chain(
					made.replaced
						.iter()
						.map(|count| SmolStr::from(count.to_string())),
				)
				.collect()
			},
			move |ids| {
				Box::pin(async move {
					let GoogleSlidesWritten {
						id,
						title,
						url,
						revision,
						slides: counts,
					} = reader.written(ids).await?;
					GoogleSlidesReplaced {
						id,
						title,
						url,
						revision,
						replaced: counts
							.iter()
							.map(|count| count.parse::<usize>())
							.collect::<Result<_, _>>()?,
					}
					.xok()
				})
			},
		)
	}

	/// What an act told of before had written, its presentation as it is now.
	async fn written(&self, ids: Vec<SmolStr>) -> Result<GoogleSlidesWritten> {
		let [id, revision, slides @ ..] = ids.as_slice() else {
			bevybail!("its receipt names no presentation");
		};
		let id = GoogleSlidesId::parse(id)?;
		GoogleSlidesWritten {
			url: id.url(),
			title: self.heading(&id).await?.title,
			id,
			revision: Some(revision.clone())
				.filter(|revision| !revision.is_empty()),
			slides: slides.to_vec(),
		}
		.xok()
	}
}

impl GoogleSlidesWritten {
	fn ids(&self) -> Vec<SmolStr> {
		[
			self.id.as_str().into(),
			self.revision.clone().unwrap_or_default(),
		]
		.into_iter()
		.chain(self.slides.clone())
		.collect()
	}
}
