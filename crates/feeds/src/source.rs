//! [`FeedSource`], one feed's address and what was read there.
use crate::document::*;
use crate::markup::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// One feed, asked for at its address and no other.
#[derive(Debug, Clone)]
pub(crate) struct FeedSource {
	/// What the scene calls it.
	pub name: SmolStr,
	pub address: FeedAddress,
	pub api: ApiClient,
}

/// Where a feed is.
#[derive(Clone)]
pub(crate) enum FeedAddress {
	/// One a scene may show, or the next a feed links.
	Public(Url),
	/// One that whoever has it may read, ie a member's own.
	Secret(SecretAddress),
	/// One a secret address led to, as secret as it is.
	Hidden(Url),
}

impl core::fmt::Debug for FeedAddress {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		match self {
			Self::Public(url) => write!(f, "{url}"),
			Self::Secret(_) | Self::Hidden(_) => {
				write!(f, "a secret address")
			}
		}
	}
}

impl FeedAddress {
	pub async fn url(&self) -> Result<Url> {
		match self {
			Self::Public(url) | Self::Hidden(url) => url.clone().xok(),
			Self::Secret(address) => address.url().await,
		}
	}
}

/// Sends a request to the [`FeedAddress`] among its extensions, so an address
/// is only ever put on the request that leaves, and an error is cleared of it.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FeedAuth;

impl RequestAuth for FeedAuth {
	fn authorize(
		&self,
		mut request: Request,
	) -> SendBoxedFuture<Result<Request>> {
		Box::pin(async move {
			let address = request
				.extensions
				.get::<FeedAddress>()
				.cloned()
				.ok_or_else(|| bevyhow!("a request to no address"))?;
			*request.url_mut() = address.url().await?;
			request.xok()
		})
	}
}

/// Reads a reply as [`StatusReader`] does, but for a redirect, which is
/// followed here, each address checked before it is asked
/// ([RFC 9110, 15.4](https://www.rfc-editor.org/rfc/rfc9110.txt)).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FeedReply;

impl FeedReply {
	fn is_redirect(status: StatusCode) -> bool {
		matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
	}
}

impl ReplyReader for FeedReply {
	fn read(
		&self,
		action: &str,
		status: StatusCode,
		headers: &HeaderMap,
		body: &[u8],
	) -> Option<ApiFailure> {
		match Self::is_redirect(status) {
			true => None,
			false => StatusReader.read(action, status, headers, body),
		}
	}
}

/// Where an address a publisher chose may send this runtime.
pub(crate) struct FeedTarget;

impl FeedTarget {
	/// Where `location`, answered at `here`, leads: `None` where it is no web
	/// address, leaves https, or is another host inside this one's network.
	pub fn redirected(here: &Url, location: &str) -> Option<Url> {
		FeedAddresses::resolve(Some(here), location)
			.and_then(|url| Url::parse_absolute(url).ok())
			.filter(|url| url.scheme().is_http())
			.filter(|url| {
				url.scheme().is_secure() || !here.scheme().is_secure()
			})
			.filter(|url| url.host() == here.host() || !Self::is_inner(url))
	}

	/// Whether `url` names a machine of this one's own network by its address
	/// or as `localhost`. A name that resolves to one is not seen.
	pub fn is_inner(url: &Url) -> bool {
		// a user before the host hides it from whoever reads the host
		if url
			.authority()
			.is_some_and(|authority| authority.contains('@'))
		{
			return true;
		}
		let Some(host) = url.host() else {
			return true;
		};
		let host = host.trim_start_matches('[').trim_end_matches(']');
		let host = host.trim_end_matches('.');
		if Url::is_loopback_host(host) {
			return true;
		}
		match host.parse::<core::net::IpAddr>() {
			Ok(core::net::IpAddr::V4(address)) => Self::is_inner_v4(address),
			Ok(core::net::IpAddr::V6(address)) => {
				let first = address.segments()[0];
				address.is_unspecified()
					|| first & 0xfe00 == 0xfc00
					|| first & 0xffc0 == 0xfe80
					|| address.to_ipv4_mapped().is_some_and(Self::is_inner_v4)
			}
			// a number written another way is still an address, ie `127.1`
			Err(_) => host.rsplit('.').next().is_some_and(|last| {
				last.starts_with("0x")
					|| !last.is_empty()
						&& last.bytes().all(|byte| byte.is_ascii_digit())
			}),
		}
	}

	fn is_inner_v4(address: core::net::Ipv4Addr) -> bool {
		address.is_loopback()
			|| address.is_private()
			|| address.is_link_local()
			|| address.is_broadcast()
			|| address.octets()[0] == 0
	}
}

/// What a server knows a file it sent by, for it to say the file is the same
/// ([RFC 9110, 13.1](https://www.rfc-editor.org/rfc/rfc9110.txt)).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct FeedValidators {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub etag: Option<SmolStr>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub last_modified: Option<SmolStr>,
}

/// What asking for a feed's file answers.
pub(crate) enum FeedAnswer {
	/// It is the one the validators sent are of.
	Unchanged,
	Read(FeedFile),
}

/// A feed's file, just read.
#[derive(Debug, Clone)]
pub(crate) struct FeedFile {
	/// Where it was read from, after any redirect.
	pub address: FeedAddress,
	pub document: Arc<FeedDocument>,
	pub validators: FeedValidators,
}

impl FeedSource {
	/// The most that is read of an answer, no file near it being a feed.
	const BOUNDS: AnswerBounds = AnswerBounds {
		max_bytes: 32 * 1024 * 1024,
		timeout: Duration::from_secs(30),
	};
	const ACCEPT: &'static str = "application/feed+json, \
		application/rss+xml, application/atom+xml, application/json;q=0.9, \
		application/xml;q=0.9, text/xml;q=0.8, */*;q=0.1";
	/// The most redirects followed for one file.
	const MOST_REDIRECTS: usize = 10;

	/// Ask for its newest items, unless they are those `known`.
	pub async fn ask(&self, known: &FeedValidators) -> Result<FeedAnswer> {
		self.fetch(&self.address, known, false).await
	}

	/// Its newest items.
	pub async fn read(&self) -> Result<FeedFile> {
		match self.ask(&default()).await? {
			FeedAnswer::Read(file) => file.xok(),
			FeedAnswer::Unchanged => {
				Err(self.unread("it answered that nothing changed, unasked"))
			}
		}
	}

	/// The file of older items `older` names, as the file at `address` does.
	///
	/// # Errors
	/// Errors where that is another host's, a publisher choosing the address
	/// and this runtime being who asks.
	pub async fn older(
		&self,
		address: &FeedAddress,
		older: &str,
	) -> Result<FeedFile> {
		let here = address.url().await?;
		let there = FeedAddresses::resolve(Some(&here), older)
			.and_then(|url| Url::parse(url).ok())
			.filter(|url| {
				url.host_and_port() == here.host_and_port()
					&& (url.scheme() == here.scheme()
						|| url.scheme().is_secure())
			})
			.ok_or_else(|| {
				self.unread("its older items are at another host")
			})?;
		let there = self.led_to(there);
		match self.fetch(&there, &default(), true).await? {
			FeedAnswer::Read(file) => file.xok(),
			FeedAnswer::Unchanged => {
				Err(self.unread("it answered that nothing changed, unasked"))
			}
		}
	}

	/// An address the feed led to, as secret as the feed's own.
	fn led_to(&self, url: Url) -> FeedAddress {
		match self.address {
			FeedAddress::Public(_) => FeedAddress::Public(url),
			_ => FeedAddress::Hidden(url),
		}
	}

	/// Ask for the file at `address`, following where it has moved, on its own
	/// host alone where `is_same_host`.
	async fn fetch(
		&self,
		address: &FeedAddress,
		known: &FeedValidators,
		is_same_host: bool,
	) -> Result<FeedAnswer> {
		// 1. ask, unless it is still what is known
		let mut address = address.clone();
		let mut redirects = 0;
		let answer = loop {
			let mut request = Request::get("")
				.with_header_raw("accept", Self::ACCEPT)
				.with_bounds(Self::BOUNDS);
			// a browser follows its own, and shows nothing of one it does not
			if cfg!(not(target_arch = "wasm32")) {
				request = request.with_redirects(Redirects::None);
			}
			if let Some(etag) = &known.etag {
				request = request.with_header_raw("if-none-match", etag);
			}
			if let Some(modified) = &known.last_modified {
				request =
					request.with_header_raw("if-modified-since", modified);
			}
			request.extensions.insert(address.clone());
			let answer =
				self.api.send(&self.action(), request, Resend::Safe).await?;
			if !FeedReply::is_redirect(answer.status()) {
				break answer;
			}
			if redirects == Self::MOST_REDIRECTS {
				return Err(self.unread("it redirects too many times"));
			}
			redirects += 1;
			let here = address.url().await?;
			let there = answer
				.headers()
				.first_raw("location")
				.and_then(|location| FeedTarget::redirected(&here, location))
				.filter(|there| {
					!is_same_host
						|| there.host_and_port() == here.host_and_port()
				})
				.ok_or_else(|| {
					self.unread("it redirects where it may not be sent")
				})?;
			address = self.led_to(there);
		};
		if answer.status() == StatusCode::NOT_MODIFIED {
			return FeedAnswer::Unchanged.xok();
		}

		// 2. read it, a secret address being no base to resolve others by
		let base = match (&self.address, &address) {
			(FeedAddress::Public(_), FeedAddress::Public(url)) => {
				Some(url.clone())
			}
			_ => None,
		};
		let header =
			|name: &str| answer.headers().first_raw(name).map(SmolStr::new);
		let mut document = FeedDocument::read(
			&self.name,
			&answer.body,
			header("content-type").as_deref(),
			base,
		)
		.map_err(|err| self.unread(&err.to_string()))?;

		// 3. a hub in the answer's own links stands before one in the file
		// (https://www.w3.org/TR/websub/#discovery)
		let links = answer.headers().get_raw("link");
		if let Some(links) = links
			&& let Some(hub) = HeaderLinks::find(links, "hub")
			&& let FeedAddress::Public(url) = &address
		{
			let whole = |link: String| FeedAddresses::resolve(Some(url), &link);
			document.hub = whole(hub);
			document.topic = HeaderLinks::find(links, "self")
				.and_then(whole)
				.or(document.topic);
		}
		// where a secret feed moved to is as secret, and is in no listing
		if !matches!(self.address, FeedAddress::Public(_))
			&& document.about.moved_to.take().is_some()
		{
			warn!(
				"the feed `{}` says it has moved: copy its new address",
				self.name
			);
		}
		FeedAnswer::Read(FeedFile {
			address,
			document: Arc::new(document),
			validators: FeedValidators {
				etag: header("etag"),
				last_modified: header("last-modified"),
			},
		})
		.xok()
	}

	fn action(&self) -> String { format!("read the feed `{}`", self.name) }

	/// That what it answered cannot be read.
	pub fn unread(&self, why: &str) -> BevyError {
		self.error(ApiFailureKind::Invalid, why)
	}

	pub fn error(&self, kind: ApiFailureKind, why: &str) -> BevyError {
		ApiError {
			product: Feeds::ID.into(),
			action: self.action().into(),
			failure: ApiFailure::new(kind, why),
		}
		.into()
	}
}

/// Reads `Link` headers, ie `<https://hub.example.com/>; rel="hub"`.
struct HeaderLinks;

impl HeaderLinks {
	/// The address of the first link whose relations hold `rel`, but for one
	/// whose `anchor` makes it about something else
	/// ([RFC 8288, 3.2 and 3.3](https://www.rfc-editor.org/rfc/rfc8288.txt)).
	fn find(headers: &[String], rel: &str) -> Option<String> {
		headers.iter().find_map(|header| {
			let mut rest = header.as_str();
			while let Some((_, link)) = rest.split_once('<') {
				let (address, after) = link.split_once('>')?;
				// its parameters reach to the comma before the next
				let end = after.find(",").map_or(after.len(), |_| {
					after.find('<').unwrap_or(after.len())
				});
				let params = || {
					after[..end].split(';').filter_map(|param| {
						let (name, value) = param.split_once('=')?;
						let value = value.trim().trim_end_matches(',').trim();
						Some((name.trim(), value.trim_matches('"')))
					})
				};
				let holds = params()
					.find(|(name, _)| name.eq_ignore_ascii_case("rel"))
					.is_some_and(|(_, value)| {
						value
							.split_whitespace()
							.any(|said| said.eq_ignore_ascii_case(rel))
					});
				let is_anchored = params()
					.any(|(name, _)| name.eq_ignore_ascii_case("anchor"));
				if holds && !is_anchored {
					return Some(address.to_string());
				}
				rest = &after[end..];
			}
			None
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Where a secret address leads is shown no more than it is.
	#[beet::test]
	fn hides_where_a_secret_led() {
		let there = "https://www.example.com/secret";
		format!("{:?}", FeedAddress::Hidden(Url::parse(there).unwrap()))
			.xpect_eq("a secret address");
		let secret = StoredSecret::new(
			SecretStore::new(MemorySecretStore::default()),
			SecretRef::new("FEED"),
		);
		let source = FeedSource {
			name: "members".into(),
			address: FeedAddress::Secret(SecretAddress::new(secret, "")),
			api: ApiClient::new(
				Feeds::ID,
				default(),
				Arc::new(FeedAuth),
				FeedReply,
			),
		};
		let led = source.led_to(Url::parse(there).unwrap());
		matches!(led, FeedAddress::Hidden(_)).xpect_true();
	}

	#[beet::test]
	fn finds_a_link_by_its_relation() {
		let links = [
			"</style.css>; rel=preload; title=\"a, b\"".to_string(),
			"<https://hub.example.com/>; rel=\"hub\", \
			 <https://www.example.com/feed>; type=x; rel=\"alternate self\""
				.to_string(),
		];
		HeaderLinks::find(&links, "hub")
			.xpect_eq(Some("https://hub.example.com/".into()));
		HeaderLinks::find(&links, "self")
			.xpect_eq(Some("https://www.example.com/feed".into()));
		HeaderLinks::find(&links, "next").xpect_none();
		// one about something else is not about this feed (RFC 8288, 3.2), and
		// only the first `rel` counts (3.3)
		let links = ["<https://no.example.com/>; rel=hub; anchor=\"/other\", \
			 <https://also.example.com/>; rel=alternate; rel=hub"
			.to_string()];
		HeaderLinks::find(&links, "hub").xpect_none();
	}
}
