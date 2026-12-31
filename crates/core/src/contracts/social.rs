//! Social posts: public posts from an organization's own page or profile, ie
//! on LinkedIn.
//!
//! It is `SocialPost` throughout, a bare post being one of a thread. Beet's
//! `FeedPost` stays the record Bluesky keeps, and is what a Bluesky provider
//! would write one as.
use crate::prelude::*;
use beet::prelude::*;
use std::borrow::Cow;

vendor_ids! {
	pub struct SocialPostId;
}

/// One social account an organization posts from.
pub trait SocialProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: SocialAbility) -> Option<&'static str>;

	fn text_limit(&self) -> TextLimit;
	/// The text of `post` as [`text_limit`](Self::text_limit) counts it, ie
	/// with each link cut to what the vendor counts one as.
	fn counted<'a>(&self, post: &'a SocialPost) -> Cow<'a, str> {
		Cow::Borrowed(&post.text)
	}
	/// Refuse what is known to be refused, calling nobody.
	fn check(&self, post: &SocialPost, time: PublishTime) -> Result;
	/// Upload what the post embeds until the vendor would publish it. Nobody
	/// can see the result.
	fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Reply<PreparedSocialPost>;
	/// Make it public, or schedule it.
	fn publish(
		&self,
		prepared: PreparedSocialPost,
		token: CallToken,
	) -> Reply<SocialReceipt>;
	/// Drop a prepared post, by default leaving it to expire.
	fn discard(&self, prepared: PreparedSocialPost) -> Reply {
		let _ = prepared;
		Box::pin(async { Ok(()) })
	}
	fn status(&self, id: SocialPostId) -> Reply<SocialPostState>;
	/// Public posts, newest first.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>>;

	// by ability

	/// For good, its replies with it.
	fn remove(&self, id: SocialPostId) -> Reply {
		let _ = id;
		Unsupported::reply(self, SocialAbility::Remove)
	}
}

#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect,
)]
pub enum SocialAbility {
	TextAlone,
	Link,
	Images,
	/// Images whose store serves no public url.
	PrivateImages,
	Video,
	Schedule,
	Remove,
}

/// A past `At` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum PublishTime {
	Now,
	At(Timestamp),
}

#[derive(Debug, Clone)]
pub struct SocialPost {
	/// Empty only beside an embed.
	pub text: String,
	/// Of a video, album or link, refused by an account that shows none.
	pub title: Option<SmolStr>,
	pub embed: Option<SocialEmbed>,
}

impl SocialPost {
	/// The text with an embedded link after it, for a vendor that makes its
	/// card from a link in the text.
	pub fn text_with_link(&self) -> Cow<'_, str> {
		match &self.embed {
			Some(SocialEmbed::Link(url)) if self.text.trim().is_empty() => {
				url.to_string().into()
			}
			Some(SocialEmbed::Link(url)) => {
				format!("{}\n\n{url}", self.text.trim_end()).into()
			}
			_ => self.text.as_str().into(),
		}
	}

	/// The files it embeds, each image's with its alt text.
	pub fn files(&self) -> Vec<(&Blob, Option<&str>)> {
		match &self.embed {
			Some(SocialEmbed::Images(images)) => images
				.iter()
				.map(|image| (&image.blob, Some(image.alt_text.as_str())))
				.collect(),
			Some(SocialEmbed::Video(blob)) => vec![(blob, None)],
			Some(SocialEmbed::Link(_)) | None => Vec::new(),
		}
	}
}

/// The word of `FeedPost::embed`.
#[derive(Debug, Clone)]
pub enum SocialEmbed {
	Link(Url),
	Images(Vec<SocialImage>),
	Video(Blob),
}

/// `alt_text` is refused empty.
#[derive(Debug, Clone)]
pub struct SocialImage {
	pub blob: Blob,
	pub alt_text: String,
}

#[derive(Debug, Clone)]
pub struct PreparedSocialPost {
	pub post: SocialPost,
	pub time: PublishTime,
	pub upload_ids: Vec<SmolStr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SocialReceipt {
	pub id: SocialPostId,
	pub state: SocialPostState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum SocialPostState {
	/// Accepted, still processed or moderated.
	Processing,
	Scheduled(Timestamp),
	Published {
		url: Option<Url>,
	},
	/// Refused after it was accepted, in the vendor's words.
	Rejected(SmolStr),
	Unknown(SmolStr),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SocialPostEntry {
	pub id: SocialPostId,
	pub text: String,
	pub published_at: Timestamp,
	pub url: Option<Url>,
}

/// Nothing of the post is public.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("refused, and nothing of the post is public: {message}")]
pub struct SocialRefused {
	pub reason: SocialRefusal,
	pub message: SmolStr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SocialRefusal {
	TextTooLong { limit: TextLimit, found: TextLength },
	Media,
	Duplicate,
	Quota,
	NotAllowed,
	Unknown(SmolStr),
}

contract_handle! {
	/// The social account of the product it was landed by.
	pub struct SocialClient(SocialProvider, SocialAbility);
	fn discard(prepared: PreparedSocialPost) -> ();
	fn status(id: SocialPostId) -> SocialPostState;
	fn list(page: Option<PageCursor>) -> Paged<SocialPostEntry>;
	fn remove(id: SocialPostId) -> (), needs Remove;
}

impl SocialClient {
	/// Check, prepare and publish.
	pub async fn post(
		&self,
		post: SocialPost,
		time: PublishTime,
		token: CallToken,
	) -> Result<SocialReceipt> {
		self.check(&post, time)?;
		let prepared = self.prepare(post, time).await?;
		self.publish(prepared, token).await
	}

	/// Read the state until it is no longer `Processing`, or `wait` ends.
	pub async fn settled(
		&self,
		id: SocialPostId,
		wait: Duration,
	) -> Result<SocialPostState> {
		const LONGEST_PAUSE: Duration = Duration::from_secs(30);
		let mut waited = Duration::ZERO;
		let mut pause = Duration::from_secs(1);
		loop {
			let state = self.status(id.clone()).await?;
			if state != SocialPostState::Processing || waited >= wait {
				return Ok(state);
			}
			let next = pause.min(wait - waited);
			time_ext::sleep(next).await;
			waited += next;
			pause = (pause * 2).min(LONGEST_PAUSE);
		}
	}

	/// [`SocialProvider::text_limit`].
	pub fn text_limit(&self) -> TextLimit { self.provider.text_limit() }

	/// Refuse what the account lacks or what is known to be refused, calling
	/// nobody.
	pub fn check(&self, post: &SocialPost, time: PublishTime) -> Result {
		match &post.embed {
			None => {
				self.require(SocialAbility::TextAlone)?;
				if post.text.trim().is_empty() {
					bevybail!("a post says something or embeds something");
				}
			}
			Some(SocialEmbed::Link(_)) => self.require(SocialAbility::Link)?,
			Some(SocialEmbed::Images(images)) => {
				self.require(SocialAbility::Images)?;
				if images.is_empty() {
					bevybail!("a post embedding images holds at least one");
				}
				if let Some(image) =
					images.iter().find(|image| image.alt_text.trim().is_empty())
				{
					bevybail!("image `{}` has no alt text", image.blob.path());
				}
			}
			Some(SocialEmbed::Video(_)) => {
				self.require(SocialAbility::Video)?
			}
		}
		if let PublishTime::At(at) = time {
			self.require(SocialAbility::Schedule)?;
			if at <= Timestamp::now() {
				bevybail!("{} is past", at.format_iso8601());
			}
		}
		let limit = self.text_limit();
		if let Some(found) = limit.exceeded_by(&self.provider.counted(post)) {
			return Err(SocialRefused {
				message: format!(
					"the text is {}, and `{}` takes {limit}",
					limit.describe(&found),
					self.provider.id()
				)
				.into(),
				reason: SocialRefusal::TextTooLong { limit, found },
			}
			.into());
		}
		self.provider.check(post, time)
	}

	/// [`SocialProvider::prepare`].
	pub async fn prepare(
		&self,
		post: SocialPost,
		time: PublishTime,
	) -> Result<PreparedSocialPost> {
		if let Some(SocialEmbed::Images(images)) = &post.embed
			&& !self.supports(SocialAbility::PrivateImages)
		{
			for image in images {
				if image.blob.public_url().await?.is_none() {
					self.require(SocialAbility::PrivateImages)?;
				}
			}
		}
		self.provider.prepare(post, time).await
	}

	/// [`SocialProvider::publish`], once for each token.
	pub async fn publish(
		&self,
		prepared: PreparedSocialPost,
		token: CallToken,
	) -> Result<SocialReceipt> {
		// a minted token keeps no receipt, so nothing is read to digest
		let digest = match token.is_minted() {
			true => None,
			false => Some(
				SocialPostDigest::read(&prepared.post, prepared.time).await?,
			),
		};
		let provider = self.provider.clone();
		let reader = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"social/publish",
			token,
			digest,
			move |token| provider.publish(prepared, token),
			|receipt| vec![receipt.id.clone().into()],
			move |ids| {
				Box::pin(async move {
					let [id] = ids.as_slice() else {
						bevybail!("the receipt names no social post");
					};
					let id = SocialPostId::parse(id)?;
					let state = reader.status(id.clone()).await?;
					SocialReceipt { id, state }.xok()
				})
			},
		)
		.await
	}
}

/// Several accounts given the same post: every one checked, every one
/// prepared, and published only when all would take it.
#[derive(Debug, Clone)]
pub struct SocialClients(Vec<SocialClient>);

/// What each account did, by its product.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SocialReport(pub Vec<(SmolStr, SocialOutcome)>);

/// `Held` would have taken it, held back as another refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum SocialOutcome {
	Accepted(SocialReceipt),
	Failed(String),
	Held,
}

impl SocialClients {
	pub fn new(clients: Vec<SocialClient>) -> Self { Self(clients) }

	/// The account `caller` is beneath, then the one at each of `routes`, ie
	/// `linkedin`, in the url space both are in.
	///
	/// # Errors
	/// Errors where a route has no account mounting `social/publish`, so none
	/// posts that its scene did not let post, or where one is named twice.
	pub async fn at(
		caller: &AsyncEntity,
		routes: Vec<SmolStr>,
	) -> Result<Self> {
		caller
			.with_state::<(AncestorQuery<&RouteTree>, AncestorQuery<&SocialClient>), _>(
				move |entity, (trees, accounts)| -> Result<Self> {
					let tree = trees.get(entity)?;
					let mut found = vec![accounts.get_entity(entity)?];
					for route in routes {
						let publish = format!("{route}/social/publish");
						let node = find_route(tree, &publish)?;
						let account = accounts.get_entity(node.entity)?;
						if found.contains(&account) {
							bevybail!(
								"account `{route}` is given the post twice"
							);
						}
						found.push(account);
					}
					found
						.into_iter()
						.map(|account| accounts.get(account).cloned())
						.collect::<Result<Vec<_>>>()?
						.xmap(Self)
						.xok()
				},
			)
			.await?
	}

	/// Every account's outcome, in the order given.
	pub async fn post(
		&self,
		post: SocialPost,
		time: PublishTime,
		token: CallToken,
	) -> SocialReport {
		// what each knows it would refuse, calling nobody
		let checked = self
			.0
			.iter()
			.map(|client| client.check(&post, time))
			.collect::<Vec<_>>();
		if checked.iter().any(Result::is_err) {
			return self.held(checked);
		}

		// what each vendor would refuse, nobody seeing it
		let mut prepared = Vec::new();
		for client in &self.0 {
			prepared.push(client.prepare(post.clone(), time).await);
		}
		if prepared.iter().any(Result::is_err) {
			let mut refusals = Vec::new();
			for (client, prepared) in self.0.iter().zip(prepared) {
				refusals.push(match prepared {
					Ok(prepared) => {
						if let Err(err) = client.discard(prepared).await {
							warn!("{client:?} kept a prepared post: {err}");
						}
						Ok(())
					}
					Err(err) => Err(err),
				});
			}
			return self.held(refusals);
		}

		// all would take it
		let mut outcomes = Vec::new();
		for (client, prepared) in
			self.0.iter().zip(prepared.into_iter().flatten())
		{
			let outcome = match client.publish(prepared, token.clone()).await {
				Ok(receipt) => SocialOutcome::Accepted(receipt),
				Err(err) => SocialOutcome::Failed(SocialOutcome::reason(&err)),
			};
			outcomes.push((client.provider.id().into(), outcome));
		}
		SocialReport(outcomes)
	}

	/// The report of a post nobody published, a refusal for each that made one.
	fn held(&self, refusals: Vec<Result>) -> SocialReport {
		self.0
			.iter()
			.zip(refusals)
			.map(|(client, refusal)| {
				let outcome = match refusal {
					Ok(()) => SocialOutcome::Held,
					Err(err) => {
						SocialOutcome::Failed(SocialOutcome::reason(&err))
					}
				};
				(client.provider.id().into(), outcome)
			})
			.collect::<Vec<_>>()
			.xmap(SocialReport)
	}
}

impl SocialOutcome {
	/// An error's message, without where in the code it was raised.
	fn reason(err: &BevyError) -> String {
		match err.downcast_ref::<BevyhowError>() {
			Some(err) => err.message.clone(),
			None => err.to_string().trim().to_string(),
		}
	}
}

impl SocialPost {
	/// The post announcing a page, by the rule of Beet's own announcement on
	/// Bluesky: the page's description as the text and the page as the link.
	///
	/// # Errors
	/// Errors where the page has no description.
	pub fn announcing(meta: &DocMeta, url: Url) -> Result<Self> {
		let text = meta.description.clone().ok_or_else(|| {
			bevyhow!(
				"page `{url}` has no description, which its announcement's \
				 text is"
			)
		})?;
		Self {
			text,
			title: None,
			embed: Some(SocialEmbed::Link(url)),
		}
		.xok()
	}

	/// [`announcing`](Self::announcing) the page at `route` in the url space
	/// `caller` is in, its [`DocMeta`] read from its route.
	///
	/// # Errors
	/// Errors where no page is there, where it is a draft or unlisted, where
	/// it has no description, or where [`RuntimeConfig`] has no `homepage`.
	pub async fn announcing_route(
		caller: &AsyncEntity,
		route: SmolStr,
	) -> Result<Self> {
		caller
			.with_state::<(
				AncestorQuery<&RouteTree>,
				Query<(Option<&DocMeta>, Option<&RouteMeta>)>,
				Res<RuntimeConfig>,
				Res<DraftPolicy>,
			), _>(
				move |entity, (trees, metas, config, drafts)| -> Result<Self> {
					let node = find_route(trees.get(entity)?, &route)?;
					let (meta, route_meta) = metas.get(node.entity)?;
					if !node
						.is_public_page(meta, PageFilter::of_process(*drafts))
					{
						bevybail!("`{route}` is no page anyone could open");
					}
					if !RouteMeta::is_listed(route_meta, meta) {
						bevybail!(
							"page `{route}` is a draft or unlisted, so it is not \
						 announced"
						);
					}
					let url = config
						.absolute_url(node.path.annotated_path().as_str())?;
					Self::announcing(&meta.cloned().unwrap_or_default(), url)
				},
			)
			.await?
	}
}

/// The route at `path`, or an error naming the closest.
fn find_route<'a>(tree: &'a RouteTree, path: &str) -> Result<&'a ActionNode> {
	let segments = path
		.split('/')
		.filter(|segment| !segment.is_empty())
		.collect::<Vec<_>>();
	tree.find(&segments)
		.ok_or_else(|| match tree.closest(&segments) {
			Some(closest) => {
				bevyhow!("no route here is `{path}`, did you mean `{closest}`?")
			}
			None => bevyhow!("no route here is `{path}`"),
		})
}

/// What a receipt digests of a post, a file being its content id.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct SocialPostDigest {
	text: String,
	title: Option<SmolStr>,
	time: PublishTime,
	link: Option<Url>,
	/// Each file and its alt text.
	files: Vec<(Cid, String)>,
}

impl SocialPostDigest {
	async fn read(post: &SocialPost, time: PublishTime) -> Result<Self> {
		let mut link = None;
		let mut files = Vec::new();
		match &post.embed {
			None => {}
			Some(SocialEmbed::Link(url)) => link = Some(url.clone()),
			Some(SocialEmbed::Images(images)) => {
				for image in images {
					let cid = Cid::raw(&image.blob.get().await?);
					files.push((cid, image.alt_text.clone()));
				}
			}
			Some(SocialEmbed::Video(blob)) => {
				files.push((Cid::raw(&blob.get().await?), String::new()));
			}
		}
		Self {
			text: post.text.clone(),
			title: post.title.clone(),
			time,
			link,
			files,
		}
		.xok()
	}
}

impl Contract for SocialClient {
	const PREFIX: &'static str = "social";

	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<SocialList>("social/list"),
			Verb::read::<SocialStatus>("social/status"),
			Verb::read::<SocialCheck>("social/check"),
			Verb::shared::<SocialPublish>("social/publish")
				.and(VerbLabel::Permanent),
			Verb::shared::<SocialRemove>("social/remove")
				.and(VerbLabel::Permanent)
				.shows(describe_post),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// The account's public posts, newest first, a page at a time.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SocialList(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let posts = SocialClient::of(&cx.caller)
		.await?
		.list(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &posts)
}

/// What became of a post.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SocialStatus(
	/// The post's id.
	#[param(path)]
	post: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let state = SocialClient::of(&cx.caller)
		.await?
		.status(SocialPostId::parse(&post)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &state)
}

/// What [`SocialCheck`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialCheckInput {
	pub post: SocialPostInput,
	/// When it would go out, now where left out.
	#[serde(default)]
	pub at: Option<PrecisionDate>,
}

/// Whether the account would take a post, asking the vendor nothing.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SocialCheck(
	cx: ActionContext<SocialCheckInput>,
) -> Result<MediaBytes> {
	let client = SocialClient::of(&cx.caller).await?;
	let SocialCheckInput { post, at } = cx.input;
	let post = post.into_post(&cx.caller).await?;
	client.check(&post, PublishTime::from_input(at)?)?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// What [`SocialPublish`] reads as its JSON body: a `post`, or a `page` to
/// announce.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialPublishInput {
	/// Left out beside a `page`.
	#[serde(default)]
	pub post: Option<SocialPostInput>,
	/// The route of a page here, ie `blog/open-day`, whose description is the
	/// text and whose address is the link.
	#[serde(default)]
	pub page: Option<SmolStr>,
	/// Other accounts here given the same post, each by the route of its tag,
	/// ie `linkedin`. None publishes unless all would take it.
	#[serde(default)]
	pub to: Vec<SmolStr>,
	/// When it goes out, now where left out.
	#[serde(default)]
	pub at: Option<PrecisionDate>,
	/// Names this act, so asking again posts once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Make a post public, or schedule it, answering its receipt, or with `to`
/// what came of it at each account.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SocialPublish(
	cx: ActionContext<SocialPublishInput>,
) -> Result<MediaBytes> {
	let SocialPublishInput {
		post,
		page,
		to,
		at,
		token,
	} = cx.input;
	let post = match (post, page) {
		(Some(post), None) => post.into_post(&cx.caller).await?,
		(None, Some(page)) => {
			SocialPost::announcing_route(&cx.caller, page).await?
		}
		_ => bevybail!("give a `post` or the `page` to announce, one of them"),
	};
	let time = PublishTime::from_input(at)?;
	let token = token.map_or_else(CallToken::mint, CallToken::new);
	if to.is_empty() {
		let receipt = SocialClient::of(&cx.caller)
			.await?
			.post(post, time, token)
			.await?;
		return MediaBytes::serialize(MediaType::Json, &receipt);
	}
	let report = SocialClients::at(&cx.caller, to)
		.await?
		.post(post, time, token)
		.await;
	MediaBytes::serialize(MediaType::Json, &report)
}

/// Remove a post for good, its replies with it.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn SocialRemove(
	/// The post's id.
	#[param(path)]
	post: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	SocialClient::of(&cx.caller)
		.await?
		.remove(SocialPostId::parse(&post)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// What the post a call names says, for whoever is asked to consent to it: its
/// text where it is among the newest, else its address.
async fn describe_post(cx: ActionContext<Request>) -> Result<String> {
	let post = SocialPostId::parse(&Verb::argument(&cx.input, "post")?)?;
	let client = SocialClient::of(&cx.caller).await?;
	let newest = client.list(None).await?;
	if let Some(found) = newest.items.into_iter().find(|entry| entry.id == post)
	{
		return format!("the post `{}`", found.text).xok();
	}
	match client.status(post.clone()).await? {
		SocialPostState::Published { url: Some(url) } => {
			format!("the post at {url}")
		}
		_ => format!("an older post, of id `{post}`"),
	}
	.xok()
}

/// A [`SocialPost`] as a verb's body holds it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialPostInput {
	/// Empty only beside an embed.
	#[serde(default)]
	pub text: String,
	/// Of a video or album.
	#[serde(default)]
	pub title: Option<SmolStr>,
	#[serde(default)]
	pub embed: Option<SocialEmbedInput>,
}

/// A [`SocialEmbed`] as a verb's body holds it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocialEmbedInput {
	Link(Url),
	Images(Vec<SocialImageInput>),
	Video(FileArgument),
}

/// A [`SocialImage`] as a verb's body holds it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SocialImageInput {
	pub file: FileArgument,
	pub alt_text: String,
}

impl SocialPostInput {
	async fn into_post(self, caller: &AsyncEntity) -> Result<SocialPost> {
		let embed = match self.embed {
			None => None,
			Some(SocialEmbedInput::Link(url)) => Some(SocialEmbed::Link(url)),
			Some(SocialEmbedInput::Images(inputs)) => {
				let mut images = Vec::new();
				for SocialImageInput { file, alt_text } in inputs {
					let blob = Self::blob(file, caller).await?;
					images.push(SocialImage { blob, alt_text });
				}
				Some(SocialEmbed::Images(images))
			}
			Some(SocialEmbedInput::Video(file)) => {
				Some(SocialEmbed::Video(Self::blob(file, caller).await?))
			}
		};
		SocialPost {
			text: self.text,
			title: self.title,
			embed,
		}
		.xok()
	}

	/// A file of the package where it is kept, so one with a public url keeps
	/// it, and any other in memory under its name.
	async fn blob(file: FileArgument, caller: &AsyncEntity) -> Result<Blob> {
		if let FileArgument {
			name: None,
			media_type: None,
			source: FileArgumentSource::Path(path),
		} = &file
		{
			return caller
				.world()
				.with(PackageStore::get)
				.await?
				.blob(path.clone())
				.xok();
		}
		let name = file.name().ok_or_else(|| {
			bevyhow!("name the file given as base64, ie `photo.jpg`")
		})?;
		let bytes = file.read(caller).await?;
		// a blob's type is its name's
		if MediaType::from_path(name.as_str()) != *bytes.media_type() {
			bevybail!(
				"`{name}` is not named as {} is: end it with that type's \
				 extension",
				bytes.media_type()
			);
		}
		let blob = BlobStore::temp().blob(FwdPath::new(&name)?);
		blob.insert(bytes).await?;
		Ok(blob)
	}
}

impl PublishTime {
	/// The time a verb's `at` names, a day meaning its start.
	pub(super) fn from_input(at: Option<PrecisionDate>) -> Result<Self> {
		match at {
			Some(at) => Self::At(at.timestamp()?),
			None => Self::Now,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;
	use std::sync::Mutex;

	#[beet::test]
	fn puts_a_link_after_the_text() {
		let text = |text: &str, embed: Option<SocialEmbed>| {
			SocialPost {
				text: text.into(),
				title: None,
				embed,
			}
			.text_with_link()
			.into_owned()
		};
		let link =
			|| SocialEmbed::Link(Url::parse("https://example.com/a").unwrap());
		text("Come along\n", None).xpect_eq("Come along\n");
		text("Come along\n", Some(link()))
			.xpect_eq("Come along\n\nhttps://example.com/a");
		text(" ", Some(link())).xpect_eq("https://example.com/a");
	}

	/// An account writing down what it was asked.
	#[derive(Clone)]
	struct Account {
		id: &'static str,
		/// Refuse when prepared.
		refuses: bool,
		asked: Arc<Mutex<Vec<String>>>,
	}

	impl Account {
		fn new(
			id: &'static str,
			refuses: bool,
			asked: &Arc<Mutex<Vec<String>>>,
		) -> SocialClient {
			SocialClient::new(Self {
				id,
				refuses,
				asked: asked.clone(),
			})
		}
		fn ask(&self, what: &str) {
			self.asked
				.lock()
				.unwrap()
				.push(format!("{what} {}", self.id));
		}
	}

	impl ProductProvider for Account {
		fn id(&self) -> &'static str { self.id }
		fn describe(&self) -> String { format!("{}(test)", self.id) }
	}

	impl SocialProvider for Account {
		fn lacks(&self, ability: SocialAbility) -> Option<&'static str> {
			(ability == SocialAbility::Schedule).then_some("a test account")
		}
		fn text_limit(&self) -> TextLimit { TextLimit::BSKY_POST_TEXT }
		/// A `~` is not counted.
		fn counted<'a>(&self, post: &'a SocialPost) -> Cow<'a, str> {
			post.text.replace('~', "").into()
		}
		fn check(&self, _: &SocialPost, _: PublishTime) -> Result { Ok(()) }
		fn prepare(
			&self,
			post: SocialPost,
			time: PublishTime,
		) -> Reply<PreparedSocialPost> {
			self.ask("prepare");
			let refuses = self.refuses;
			Box::pin(async move {
				if refuses {
					bevybail!("the image is too small");
				}
				PreparedSocialPost {
					post,
					time,
					upload_ids: default(),
				}
				.xok()
			})
		}
		fn publish(
			&self,
			_: PreparedSocialPost,
			_: CallToken,
		) -> Reply<SocialReceipt> {
			self.ask("publish");
			Box::pin(async {
				SocialReceipt {
					id: SocialPostId::parse("1")?,
					state: SocialPostState::Processing,
				}
				.xok()
			})
		}
		fn discard(&self, _: PreparedSocialPost) -> Reply {
			self.ask("discard");
			Box::pin(async { Ok(()) })
		}
		fn status(&self, _: SocialPostId) -> Reply<SocialPostState> {
			Box::pin(async { Ok(SocialPostState::Published { url: None }) })
		}
		fn list(&self, _: Option<PageCursor>) -> Reply<Paged<SocialPostEntry>> {
			Box::pin(async { Ok(Paged::whole(vec![])) })
		}
	}

	fn text(text: &str) -> SocialPost {
		SocialPost {
			text: text.into(),
			title: None,
			embed: None,
		}
	}

	/// One refusal holds the others back, and what they prepared is dropped.
	#[beet::test]
	async fn posts_to_all_or_none() {
		let asked = default();
		SocialClients::new(vec![
			Account::new("willing", false, &asked),
			Account::new("refusing", true, &asked),
		])
		.post(text("Open day"), PublishTime::Now, CallToken::mint())
		.await
		.0
		.xpect_eq(vec![
			("willing".into(), SocialOutcome::Held),
			(
				"refusing".into(),
				SocialOutcome::Failed("the image is too small".into()),
			),
		]);
		asked.lock().unwrap().clone().xpect_eq(vec![
			"prepare willing".to_string(),
			"prepare refusing".to_string(),
			"discard willing".to_string(),
		]);
	}

	#[beet::test]
	async fn publishes_once_all_are_prepared() {
		let asked = default();
		SocialClients::new(vec![
			Account::new("one", false, &asked),
			Account::new("two", false, &asked),
		])
		.post(text("Open day"), PublishTime::Now, CallToken::mint())
		.await
		.0
		.iter()
		.all(|(_, outcome)| matches!(outcome, SocialOutcome::Accepted(_)))
		.xpect_true();
		asked.lock().unwrap().clone().xpect_eq(vec![
			"prepare one".to_string(),
			"prepare two".to_string(),
			"publish one".to_string(),
			"publish two".to_string(),
		]);
	}

	#[beet::test]
	fn checks_without_asking() {
		let asked = default();
		let client = Account::new("one", false, &asked);
		client.check(&text("Open day"), PublishTime::Now).xpect_ok();
		client.check(&text(" "), PublishTime::Now).xpect_err();
		client
			.check(&text(&"a~".repeat(300)), PublishTime::Now)
			.xpect_ok();
		client
			.check(&text(&"a".repeat(301)), PublishTime::Now)
			.unwrap_err()
			.to_string()
			.xpect_contains("301 graphemes");
		client
			.check(&text("Open day"), PublishTime::At(Timestamp::from_secs(0)))
			.unwrap_err()
			.to_string()
			.xpect_contains("Schedule");
		asked.lock().unwrap().xpect_empty();
	}

	#[beet::test]
	fn announces_a_page() {
		let url = Url::parse("https://example.com/open-day").unwrap();
		let mut meta = DocMeta::default();
		SocialPost::announcing(&meta, url.clone()).xpect_err();
		meta.description = Some("Come and see the garden".into());
		let post = SocialPost::announcing(&meta, url.clone()).unwrap();
		post.text.xpect_eq("Come and see the garden");
		matches!(post.embed, Some(SocialEmbed::Link(link)) if link == url)
			.xpect_true();
	}

	/// A site of one described page and one draft, with an account at `one`
	/// and at `two`, and one at `quiet` that may not post.
	fn site(asked: &Arc<Mutex<Vec<String>>>) -> (World, Entity) {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		world.insert_resource(RuntimeConfig {
			homepage: Some(Url::parse("https://example.com").unwrap()),
			..default()
		});
		let router = world.spawn(Router::with_defaults()).id();
		let meta = DocMeta {
			description: Some("Come and see the garden".into()),
			..default()
		};
		let page = |path: &str, draft: bool| {
			(
				ChildOf(router),
				render_action::fixed_func_route(path, || Element::new("p")),
				PageRoute,
				DocMeta {
					draft,
					..meta.clone()
				},
			)
		};
		world.spawn(page("open-day", false));
		world.spawn(page("plans", true));
		for id in ["one", "two", "quiet"] {
			let tag = world
				.spawn((
					ChildOf(router),
					PathPartial::new(id),
					Account::new(id, false, asked),
				))
				.id();
			if id != "quiet" {
				Verb::shared::<SocialPublish>("social/publish")
					.mount(&mut world, tag);
			}
		}
		(world, router)
	}

	async fn publish(
		(world, router): &mut (World, Entity),
		body: serde_json::Value,
	) -> Response {
		let request = Request::post("one/social/publish")
			.with_json_body(&body)
			.unwrap();
		world.entity_mut(*router).exchange(request).await
	}

	#[beet::test]
	async fn publishes_a_page_to_several() {
		let asked = default();
		let mut site = site(&asked);
		publish(
			&mut site,
			serde_json::json!({ "page": "open-day", "to": ["two"] }),
		)
		.await
		.json::<SocialReport>()
		.await
		.unwrap()
		.0
		.into_iter()
		.map(|(account, _)| account)
		.collect::<Vec<_>>()
		.xpect_eq(vec![SmolStr::from("one"), "two".into()]);
		asked.lock().unwrap().clone().xpect_eq(vec![
			"prepare one".to_string(),
			"prepare two".to_string(),
			"publish one".to_string(),
			"publish two".to_string(),
		]);
	}

	/// Nobody is asked for a post that names no page, a draft, both or
	/// neither, or an account twice or not let to post.
	#[beet::test]
	async fn refuses_to_publish_what_is_not_there() {
		let asked = default();
		let mut site = site(&asked);
		for body in [
			serde_json::json!({ "page": "closed-day" }),
			serde_json::json!({ "page": "plans" }),
			serde_json::json!({}),
			serde_json::json!({ "page": "open-day", "post": { "text": "Hi" } }),
			serde_json::json!({ "page": "open-day", "to": ["one"] }),
			serde_json::json!({ "page": "open-day", "to": ["quiet"] }),
		] {
			publish(&mut site, body)
				.await
				.status()
				.is_ok()
				.xpect_false();
		}
		asked.lock().unwrap().xpect_empty();
	}
}
