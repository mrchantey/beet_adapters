//! What a vendor's threads are asked by name, and what keeps an agent to its
//! own.
use crate::prelude::*;
use beet::prelude::*;

/// The threads the account is in.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsList(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let threads = VendorThreads::of(&cx.caller)
		.await?
		.list(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &threads)
}

/// What was said in a thread, the newest page first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsHistory(
	/// The vendor's id for the thread.
	#[param(path)]
	thread: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let posts = VendorThreads::of(&cx.caller)
		.await?
		.history(VendorThreadId::parse(&thread)?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &posts)
}

/// Who is in a thread.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsActors(
	/// The vendor's id for the thread.
	#[param(path)]
	thread: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	/// An actor with the id its own serde leaves out.
	#[derive(Serialize)]
	#[serde(transparent)]
	struct Listed(#[serde(with = "super::types::actor_serde")] ThreadActor);

	let actors = VendorThreads::of(&cx.caller)
		.await?
		.actors(VendorThreadId::parse(&thread)?, page.map(PageCursor::new))
		.await?
		.map(Listed);
	MediaBytes::serialize(MediaType::Json, &actors)
}

/// What [`VendorThreadsFile`] reads as its JSON body, a file as
/// `vendor-threads/history` lists it. A body since its reference may hold a
/// key.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VendorThreadsFileInput {
	pub file: VendorFile,
}

/// The bytes of a file somebody sent.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn VendorThreadsFile(
	cx: ActionContext<VendorThreadsFileInput>,
) -> Result<MediaBytes> {
	VendorThreads::of(&cx.caller)
		.await?
		.read_file(cx.input.file)
		.await
}

/// The threads here that somebody addressed the account in, for a vendor that
/// lists none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsSeen(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let product = VendorThreads::of(&cx.caller).await?.provider().id();
	let account = VendorThreadAddress::account_of(&cx.caller).await;
	let seen = VendorThreadLink::tables(&cx.caller)
		.await?
		.table::<VendorThreadLink>()
		.get_all()
		.await?
		.into_iter()
		.map(|link| link.address)
		.filter(|address| {
			address.product == product
				&& account.as_ref().is_none_or(|name| *name == address.account)
		})
		.map(|address| address.thread)
		.collect::<Vec<_>>();
	MediaBytes::serialize(MediaType::Json, &seen)
}

/// Mark a thread read, up to and including a post.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsMarkRead(
	/// The vendor's id for the thread.
	#[param(path)]
	thread: SmolStr,
	/// The vendor's id for the post.
	#[param(path)]
	post: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	VendorThreads::of(&cx.caller)
		.await?
		.mark_read(VendorThreadId::parse(&thread)?, VendorPostId::parse(&post)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// What [`VendorThreadsSend`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VendorThreadsSendInput {
	/// The vendor's id for the thread.
	pub thread: VendorThreadId,
	/// Markdown.
	#[serde(default)]
	pub text: Option<String>,
	#[serde(default)]
	pub files: Vec<FileArgument>,
	/// The vendor's id for the post it replies to.
	#[serde(default)]
	pub reply_to: Option<VendorPostId>,
	/// Names this act, so asking again sends once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Send a text, files or both to a thread, a text past the vendor's limit as
/// several, answering the vendor's id of each.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsSend(
	cx: ActionContext<VendorThreadsSendInput>,
) -> Result<MediaBytes> {
	let VendorThreadsSendInput {
		thread,
		text,
		files,
		reply_to,
		token,
	} = cx.input;
	let threads = VendorThreads::of(&cx.caller).await?;
	// 1. read the files, before anything is sent
	let mut posts = text.map(IntoPost::from).into_iter().collect::<Vec<_>>();
	for file in &files {
		let (media_type, bytes) = file.read(&cx.caller).await?.take();
		posts.push(IntoPost::Bytes {
			media_type,
			bytes: bytes.to_vec(),
			file_stem: file.name().map(|name| {
				name.rsplit_once('.')
					.map_or(name.as_str(), |(stem, _)| stem)
					.to_string()
			}),
		});
	}
	// 2. send
	let token = token.map(CallToken::new).unwrap_or_else(CallToken::mint);
	let sent = threads
		.send_split(thread.clone(), posts.clone(), reply_to.clone(), token)
		.await?;
	// 3. post it in the thread here too, which cannot unsend it by failing
	if let Err(err) = VendorWindow::post_sent(
		&cx.caller, &threads, thread, posts, &sent, reply_to,
	)
	.await
	{
		warn!("what was sent is not in the thread here: {err}");
	}
	MediaBytes::serialize(MediaType::Json, &sent)
}

/// The direct thread with someone, created if there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsOpen(
	/// Who, as `vendor-threads/actors` names them, ie `slack:U123`.
	#[param(path)]
	actor: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let thread = VendorThreads::of(&cx.caller)
		.await?
		.open(ActorId::parse(&actor)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &thread)
}

/// What [`VendorThreadsEdit`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VendorThreadsEditInput {
	/// The vendor's id for the thread.
	pub thread: VendorThreadId,
	/// The vendor's id for the post.
	pub post: VendorPostId,
	/// Markdown, in place of the text it has.
	pub text: String,
}

/// Replace the text of a post the account sent.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsEdit(
	cx: ActionContext<VendorThreadsEditInput>,
) -> Result<MediaBytes> {
	let VendorThreadsEditInput { thread, post, text } = cx.input;
	VendorThreads::of(&cx.caller)
		.await?
		.edit(thread, post, text)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Delete a post the account sent.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[require(KeepToOwnThread)]
pub async fn VendorThreadsDelete(
	/// The vendor's id for the thread.
	#[param(path)]
	thread: SmolStr,
	/// The vendor's id for the post.
	#[param(path)]
	post: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	VendorThreads::of(&cx.caller)
		.await?
		.delete(VendorThreadId::parse(&thread)?, VendorPostId::parse(&post)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// The thread a call would send to, for whoever is asked to consent to it.
pub(super) async fn describe_send(
	cx: ActionContext<Request>,
) -> Result<String> {
	let input = cx.input.body.into_json::<VendorThreadsSendInput>().await?;
	thread_line(&VendorThreads::of(&cx.caller).await?, &input.thread).await
}

/// The post a call would edit, as it now reads, and its thread.
pub(super) async fn describe_edit(
	cx: ActionContext<Request>,
) -> Result<String> {
	let VendorThreadsEditInput { thread, post, .. } =
		cx.input.body.into_json().await?;
	post_line(&VendorThreads::of(&cx.caller).await?, thread, post).await
}

/// The post a call would delete, and its thread.
pub(super) async fn describe_delete(
	cx: ActionContext<Request>,
) -> Result<String> {
	let thread = VendorThreadId::parse(&Verb::argument(&cx.input, "thread")?)?;
	let post = VendorPostId::parse(&Verb::argument(&cx.input, "post")?)?;
	post_line(&VendorThreads::of(&cx.caller).await?, thread, post).await
}

/// A thread by its name, by its id where the vendor lists none, gives it no
/// name or lists it past the first few pages.
async fn thread_line(
	threads: &VendorThreads,
	thread: &VendorThreadId,
) -> Result<String> {
	/// The most pages asked for, a workspace holding thousands of channels.
	const PAGES: usize = 5;
	let mut page = None;
	if threads.supports(VendorThreadAbility::List) {
		for _ in 0..PAGES {
			let listed = threads.list(page).await?;
			let found =
				listed.items.into_iter().find(|found| found.id == *thread);
			if let Some(found) = found {
				if let Some(name) = found.name {
					return format!("the thread `{name}`").xok();
				}
				break;
			}
			page = listed.next;
			if page.is_none() {
				break;
			}
		}
	}
	format!("the thread of id `{thread}`").xok()
}

/// A post by its text where it is among its thread's newest, else by its id.
async fn post_line(
	threads: &VendorThreads,
	thread: VendorThreadId,
	post: VendorPostId,
) -> Result<String> {
	let within = thread_line(threads, &thread).await?;
	let text = match threads.supports(VendorThreadAbility::History) {
		true => threads
			.history(thread, None)
			.await?
			.items
			.into_iter()
			.find(|found| found.id == post)
			.map(|found| found.text),
		false => None,
	};
	match text {
		Some(text) => format!("the post `{text}`, in {within}"),
		None => format!("the post of id `{post}`, in {within}"),
	}
	.xok()
}

/// Middleware keeping an agent that answers a vendor's thread to that one,
/// since whoever is in it can ask the agent for another.
///
/// A verb naming no thread, ie `vendor-threads/list`, is refused it too. A
/// scene that means otherwise gives the agent a route of its own.
#[action]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_add = MiddlewareList::<Request, Response>::on_add::<Self>)]
pub async fn KeepToOwnThread(
	cx: ActionContext<(Request, Next<Request, Response>)>,
) -> Result<Response> {
	let caller = cx.caller.clone();
	let (mut request, next) = cx.take();
	let Some(call) = AgentCall::of(&request) else {
		return next.call(request).await;
	};
	let Some(own) =
		VendorWindow::holding(caller.world(), call.call().post()).await
	else {
		return next.call(request).await;
	};
	// the thread is in the path, else in the body, which is read and put back
	let named = match request.parts().captures().joined("thread") {
		Some(thread) => Some(thread),
		None => {
			let body = core::mem::take(&mut request.body).into_bytes().await?;
			let named = serde_json::from_slice::<serde_json::Value>(&body)
				.ok()
				.and_then(|body| {
					body.get("thread")?.as_str().map(str::to_string)
				});
			request.set_body(body);
			named
		}
	};
	let product = VendorThreads::of(&caller).await?.provider().id();
	let account = VendorThreadAddress::account_of(&caller).await;
	let is_own = own.product == product
		&& account.is_none_or(|account| account == own.account)
		&& named.is_some_and(|thread| thread == own.thread.as_str());
	match is_own {
		true => next.call(request).await,
		false => Err(HttpError::new(
			StatusCode::FORBIDDEN,
			format!(
				"an agent answering `{own}` works in that thread alone: name \
				 it, `{}`, or ask a person",
				own.thread
			),
		)
		.into()),
	}
}
