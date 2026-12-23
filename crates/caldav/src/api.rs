//! [`CalDavApi`], finding a person's calendars and asking of them.
use crate::dav::*;
use crate::ical::*;
use crate::object::*;
use crate::prelude::*;
use crate::reader::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// One person's calendars at a server.
#[derive(Clone)]
pub(crate) struct CalDavApi {
	/// At the server's own address, whatever is below it.
	api: ApiClient,
	/// Where to begin looking, as the account has it.
	server: Url,
	/// Never held across the calls that answer it: two first requests at once
	/// may both ask, to the same answer.
	home: Arc<Mutex<Option<CalDavHome>>>,
	/// Whether the server sends invitations, once asked.
	schedules: Arc<Mutex<Option<bool>>>,
}

/// Where a person's calendars are.
#[derive(Debug, Clone)]
pub(crate) struct CalDavHome {
	/// The server that keeps them, which may be another than was asked.
	pub origin: Url,
	/// The collection they are in.
	pub calendars: Vec<SmolStr>,
	/// The person's emails, the first being the one to invite as.
	pub addresses: Vec<SmolStr>,
	/// Where to ask when others are busy.
	pub outbox: Option<Vec<SmolStr>>,
	/// What the server calls the person.
	pub name: Option<SmolStr>,
}

impl CalDavApi {
	/// As many servers as may pass a request on.
	const HOPS: usize = 5;

	/// `api` is at `server` but for its path.
	pub fn new(api: ApiClient, server: Url) -> Self {
		Self {
			api,
			server,
			home: default(),
			schedules: default(),
		}
	}

	// ---- finding them ----

	/// Where the calendars are, looked for once
	/// ([RFC 6764 §6](https://www.rfc-editor.org/rfc/rfc6764#section-6)).
	pub async fn home(&self) -> Result<CalDavHome> {
		let held = self.home.lock();
		let held = held.unwrap_or_else(PoisonError::into_inner).clone();
		if let Some(home) = held {
			return home.xok();
		}
		let home = self.find_home().await?;
		*self.home.lock().unwrap_or_else(PoisonError::into_inner) =
			Some(home.clone());
		home.xok()
	}

	async fn find_home(&self) -> Result<CalDavHome> {
		const HOME: &str = "calendar-home-set";
		const PROPS: [&str; 5] = [
			"D:current-user-principal",
			"C:calendar-home-set",
			"C:calendar-user-address-set",
			"C:schedule-outbox-URL",
			"D:displayname",
		];
		// 1. where the account says, or else where every server is to answer
		let mut places = match self.server.path().is_empty() {
			true => vec![
				Self::origin(&self.server)
					.push(".well-known")
					.push("caldav"),
				Self::origin(&self.server).with_trailing_slash(true),
			],
			false => vec![self.server.clone()],
		};
		places.reverse();
		let mut asked = None::<(Url, DavResponse)>;
		let mut missing = None;
		while let Some(place) = places.pop() {
			match self.look_at(&place, &PROPS).await {
				Ok(found) => {
					asked = Some(found);
					break;
				}
				// a server need not answer at the first
				Err(err)
					if !places.is_empty()
						&& (Self::is(&err, ApiFailureKind::NotFound)
							|| Self::is(&err, ApiFailureKind::Invalid)) =>
				{
					missing = Some(err);
				}
				Err(err) => return Err(err),
			}
		}
		let Some((mut place, mut found)) = asked else {
			return Err(missing.unwrap_or_else(|| self.none_found()));
		};
		// 2. who that is, unless it is that already
		if found.hrefs(HOME).is_empty() {
			let principal = found
				.prop("current-user-principal")
				.ok_or_else(|| self.none_found())?;
			if principal.child("unauthenticated").is_some() {
				return Err(self.error(
					"find calendars",
					ApiFailureKind::Unauthorized,
					"the server knows nobody by this name and password",
				));
			}
			let principal = found
				.hrefs("current-user-principal")
				.first()
				.map(|href| place.join(Url::coerce(href)))
				.ok_or_else(|| self.none_found())?;
			self.check_origin(&principal)?;
			(place, found) = self.look_at(&principal, &PROPS).await?;
		}
		// 3. where their calendars are
		let home = found
			.hrefs(HOME)
			.first()
			.map(|href| place.join(Url::coerce(href)))
			.ok_or_else(|| self.none_found())?;
		self.check_origin(&home)?;
		CalDavHome {
			origin: Self::origin(&home),
			calendars: home.path().clone(),
			addresses: found
				.hrefs("calendar-user-address-set")
				.into_iter()
				.map(|href| {
					IcalAttendee::address(&IcalProperty::new("X-HREF", href))
				})
				.filter(|address| Self::is_email(address))
				.collect(),
			outbox: found
				.hrefs("schedule-outbox-URL")
				.first()
				.map(|href| place.join(Url::coerce(href)).path().clone()),
			name: found
				.text("displayname")
				.map(|name| SmolStr::new(name.trim())),
		}
		.xok()
	}

	/// The properties of `place` itself, and where it was in the end.
	async fn look_at(
		&self,
		place: &Url,
		props: &[&str],
	) -> Result<(Url, DavResponse)> {
		let mut place = place.clone();
		for _ in 0..Self::HOPS {
			let request = Self::propfind(place.path().clone(), 0, props)
				.xmap(|request| Self::slashed(request, &place));
			let asked = self
				.at(Self::origin(&place))
				.send("find calendars", request, Resend::Safe)
				.await;
			let err = match asked {
				Ok(response) => {
					let found = self.multistatus(&response)?;
					let found = found
						.responses
						.into_iter()
						.next()
						.ok_or_else(|| self.none_found())?;
					return (place, found).xok();
				}
				Err(err) => err,
			};
			let Some(moved) = Self::failure(&err)
				.filter(|failure| failure.code == CalDavReader::MOVED)
			else {
				return Err(err);
			};
			place = place.join(Url::coerce(moved.message.as_str()));
			self.check_origin(&place)?;
		}
		Err(self.none_found())
	}

	/// The password goes wherever the server it is of says, as it could itself,
	/// and nowhere in the clear.
	fn check_origin(&self, place: &Url) -> Result {
		let is_its = Self::origin(place) == Self::origin(&self.server);
		match is_its || place.scheme().is_secure() {
			true => OK,
			false => bevybail!(
				"the server of these calendars says that they are at an \
				 address without TLS, where no password is sent"
			),
		}
	}

	fn none_found(&self) -> BevyError {
		self.error(
			"find calendars",
			ApiFailureKind::NotFound,
			format!(
				"`{}` says of no calendars: give the whole address its help \
				 pages have for CalDAV",
				self.server
			),
		)
	}

	pub fn origin(place: &Url) -> Url {
		Url::new(
			place.scheme().clone(),
			place.authority().map(SmolStr::new),
			Vec::new(),
			default(),
			None,
		)
	}

	/// The api at `origin`.
	fn at(&self, origin: Url) -> ApiClient {
		self.api.clone().with_shaper(Arc::new(move |mut shaped| {
			shaped.base = origin.clone();
			Box::pin(async move { shaped.xok() })
		}))
	}

	pub fn is_email(address: &str) -> bool {
		address
			.split_once('@')
			.is_some_and(|(name, host)| !name.is_empty() && !host.is_empty())
			&& !address.contains([':', '/'])
	}

	// ---- asking of them ----

	/// Send `request`, its path being whole.
	pub async fn send(
		&self,
		action: &str,
		request: Request,
		resend: Resend,
	) -> Result<ApiResponse> {
		let origin = self.home().await?.origin;
		self.at(origin).send(action, request, resend).await
	}

	/// What `request` says of each resource.
	pub async fn ask(
		&self,
		action: &str,
		request: Request,
	) -> Result<Multistatus> {
		let response = self.send(action, request, Resend::Safe).await?;
		self.multistatus(&response)
	}

	fn multistatus(&self, response: &ApiResponse) -> Result<Multistatus> {
		Multistatus::parse(&response.body)
			.ok_or_else(|| self.unread("read calendars"))
	}

	/// A `PROPFIND`, `depth` being 0 for the resource alone and 1 for what is
	/// in it too.
	pub fn propfind(path: Vec<SmolStr>, depth: u8, props: &[&str]) -> Request {
		let body = DavXml::document("D:propfind", &DavXml::props(props));
		Self::xml(HttpMethod::Propfind, path, depth, body)
	}

	/// A `REPORT` on a collection.
	pub fn report(
		path: Vec<SmolStr>,
		depth: u8,
		tag: &str,
		body: &str,
	) -> Request {
		let body = DavXml::document(tag, body);
		Self::xml(HttpMethod::Report, path, depth, body)
	}

	/// The path of a collection, which ends in a slash.
	pub fn collection(path: Vec<SmolStr>) -> Url {
		Url::default().with_path(path).with_trailing_slash(true)
	}

	fn xml(
		method: HttpMethod,
		path: Vec<SmolStr>,
		depth: u8,
		body: String,
	) -> Request {
		Request::new(method, Self::collection(path))
			.with_header_raw("depth", &depth.to_string())
			.with_header_raw("content-type", "application/xml; charset=utf-8")
			.with_body(body)
	}

	/// `request` with a slash after its path where `place` has one.
	fn slashed(mut request: Request, place: &Url) -> Request {
		let url = request
			.url()
			.clone()
			.with_trailing_slash(place.has_trailing_slash());
		*request.url_mut() = url;
		request
	}

	/// Whether the server itself sends invitations
	/// ([RFC 6638 §2](https://www.rfc-editor.org/rfc/rfc6638#section-2)).
	pub async fn schedules(&self) -> Result<bool> {
		let held = self.schedules.lock();
		let held = *held.unwrap_or_else(PoisonError::into_inner);
		if let Some(schedules) = held {
			return schedules.xok();
		}
		let home = self.home().await?;
		let url = Self::collection(home.calendars);
		let request = Request::new(HttpMethod::Options, url);
		let response = self
			.send("ask what the server does", request, Resend::Safe)
			.await?;
		let schedules = response
			.headers
			.get_raw("dav")
			.into_iter()
			.flatten()
			.flat_map(|classes| classes.split(','))
			.any(|class| class.trim() == "calendar-auto-schedule");
		*self
			.schedules
			.lock()
			.unwrap_or_else(PoisonError::into_inner) = Some(schedules);
		schedules.xok()
	}

	// ---- what came of it ----

	/// The calendar `body` is.
	pub fn calendar(&self, action: &str, body: &[u8]) -> Result<IcalComponent> {
		core::str::from_utf8(body)
			.ok()
			.and_then(|text| IcalComponent::parse(text).ok())
			.ok_or_else(|| self.unread(action))
	}

	pub fn unread(&self, action: &str) -> BevyError {
		self.error(
			action,
			ApiFailureKind::Invalid,
			"the answer is not what the server was asked for",
		)
	}

	pub fn error(
		&self,
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.api.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	pub fn failure(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	pub fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		Self::failure(err).is_some_and(|failure| failure.kind == kind)
	}
}

/// What the account and the product share: how a client of one begins.
impl CalDavAccount {
	pub(crate) fn client(&self, api: ApiClient) -> Result<CalDavApi> {
		CalDavApi::new(api, self.server()?).xok()
	}
}
