//! What the mocks of Meta's products share.
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// A refusal in the body of
/// <https://developers.facebook.com/docs/graph-api/guides/error-handling>. No
/// page gives the status beside each, which is assumed.
pub(crate) struct MetaRefusal {
	pub status: u16,
	pub code: u32,
	pub subcode: Option<u32>,
	pub message: &'static str,
}

impl MetaRefusal {
	pub const fn new(status: u16, code: u32, message: &'static str) -> Self {
		Self {
			status,
			code,
			subcode: None,
			message,
		}
	}

	pub const INVALID: Self = Self::new(400, 100, "Invalid parameter");
	/// Its subcode is on no page, and assumed.
	pub const NOT_FOUND: Self = Self {
		subcode: Some(33),
		..Self::new(
			400,
			100,
			"Unsupported get request. Object with ID does not exist",
		)
	};

	pub fn respond(&self) -> Response {
		let mut error = json!({
			"message": format!("(#{}) {}", self.code, self.message),
			"type": "OAuthException",
			"code": self.code,
			"fbtrace_id": "EJplcsCHuLu",
		});
		if let Some(subcode) = self.subcode {
			error["error_subcode"] = subcode.into();
		}
		Response::with_json(&json!({ "error": error }))
			.unwrap()
			.with_status(StatusCode::new(self.status))
	}

	/// Refuse a request with no token of a scene's.
	pub fn check_token(parts: &RequestParts) -> Result<(), Self> {
		parts
			.headers
			.first_raw("authorization")
			.and_then(|sent| sent.strip_prefix("Bearer "))
			.filter(|sent| sent.starts_with(MockTransport::CREDENTIAL))
			.map(drop)
			.ok_or(Self::new(401, 190, "Invalid OAuth 2.0 Access Token"))
	}

	/// How each of Meta's products refuses, one being throttled by `code` and
	/// told so of `business`, by
	/// <https://developers.facebook.com/docs/graph-api/guides/error-handling>
	/// and
	/// <https://developers.facebook.com/docs/graph-api/overview/rate-limiting>.
	pub fn answer(
		refusal: MockRefusal,
		kind: &str,
		code: u32,
		business: &str,
	) -> Option<Response> {
		match refusal {
			MockRefusal::LapsedToken => Self {
				subcode: Some(463),
				..Self::new(401, 190, "Access token has expired")
			},
			MockRefusal::RefusedScope => Self::new(
				403,
				283,
				"Requires extended permission: pages_read_engagement",
			),
			MockRefusal::Forbidden => Self::new(
				400,
				368,
				"The action attempted has been deemed abusive or is otherwise \
				 disallowed",
			),
			// it is told in whole minutes, so never as seconds
			MockRefusal::Throttled { wait } if wait.as_secs() < 60 => {
				return None;
			}
			MockRefusal::Throttled { wait } => {
				let usage = json!({ business: [{
					"type": kind,
					"call_count": 100,
					"total_cputime": 25,
					"total_time": 25,
					"estimated_time_to_regain_access": wait.as_secs() / 60,
				}]});
				return Self::new(
					400,
					code,
					"There have been too many calls to this account. Wait a \
					 bit and try again.",
				)
				.respond()
				.with_header("x-business-use-case-usage", &usage.to_string())
				.xsome();
			}
			MockRefusal::NotFound => Self::NOT_FOUND,
			MockRefusal::Unavailable => {
				Self::new(500, 2, "Service temporarily unavailable")
			}
			// on no page
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.respond()
		.xsome()
	}

	/// As every page's sample has one, ie `2019-01-02T18:31:28+0000`.
	pub fn time(secs: i64) -> String {
		Timestamp::from_secs(secs)
			.format_iso8601_secs()
			.replace('Z', "+0000")
	}
}

/// The fields of a form, a file being one.
pub(crate) struct MetaForm(Vec<MultipartPart>);

impl MetaForm {
	pub fn read(
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Self, MetaRefusal> {
		parts
			.headers
			.first_raw("content-type")
			.filter(|content| content.starts_with("multipart/form-data"))
			.and_then(|content| Multipart::parse(content, body).ok())
			.map(|form| Self(form.into_parts()))
			.ok_or(MetaRefusal::INVALID)
	}
	pub fn file(&self, name: &str) -> Result<Bytes, MetaRefusal> {
		self.media(name).map(|media| media.bytes().clone())
	}
	pub fn media(&self, name: &str) -> Result<MediaBytes, MetaRefusal> {
		self.0
			.iter()
			.find(|part| part.name() == Some(name))
			.filter(|part| part.filename().is_some())
			.map(|part| part.media().clone())
			.ok_or(MetaRefusal::INVALID)
	}
	pub fn text(&self, name: &str) -> Option<String> {
		self.0
			.iter()
			.find(|part| part.name() == Some(name))
			.map(|part| part.media().as_utf8().unwrap().to_string())
	}
	pub fn number<T: core::str::FromStr>(
		&self,
		name: &str,
	) -> Result<T, MetaRefusal> {
		self.text(name)
			.and_then(|text| text.parse().ok())
			.ok_or(MetaRefusal::INVALID)
	}
}

/// The app a [`MetaAccount`](crate::prelude::MetaAccount) names, and the
/// addresses it is told at.
#[cfg(any(feature = "messenger", feature = "whatsapp"))]
#[derive(Default, Clone)]
pub(crate) struct MetaAppMock(Arc<Mutex<Vec<Json>>>);

#[cfg(any(feature = "messenger", feature = "whatsapp"))]
impl MetaAppMock {
	pub const ID: &'static str = "188559381496048";
	pub const SECRET: &'static str = "mock-credential-app";

	pub fn subscriptions(&self) -> MutexGuard<'_, Vec<Json>> {
		self.0.lock().unwrap()
	}

	/// The reply where `path` is the app's own, which it signs in as itself
	/// for.
	pub fn reply(
		&self,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Option<Result<Json, MetaRefusal>> {
		let [Self::ID, "subscriptions"] = path else {
			return None;
		};
		let token = format!("Bearer {}|{}", Self::ID, Self::SECRET);
		match parts.headers.first_raw("authorization") == Some(token.as_str()) {
			true => self.subscribe(parts, body),
			false => Err(MetaRefusal::new(
				400,
				190,
				"Invalid OAuth 2.0 Access Token",
			)),
		}
		.xsome()
	}

	/// <https://developers.facebook.com/docs/graph-api/reference/v27.0/app/subscriptions>
	fn subscribe(
		&self,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Json, MetaRefusal> {
		let mut held = self.subscriptions();
		match *parts.method() {
			HttpMethod::Get => json!({ "data": *held }).xok(),
			HttpMethod::Post => {
				let form = MetaForm::read(parts, body)?;
				let text = |name| form.text(name).ok_or(MetaRefusal::INVALID);
				text("verify_token")?;
				let object = text("object")?;
				let fields = text("fields")?
					.split(',')
					.map(|name| json!({ "name": name, "version": "v27.0" }))
					.collect::<Vec<_>>();
				held.retain(|held| held["object"] != object);
				held.push(json!({
					"object": object,
					"callback_url": text("callback_url")?,
					"active": true,
					"fields": fields,
				}));
				json!({ "success": true }).xok()
			}
			HttpMethod::Delete => {
				let object = parts.get_param("object").unwrap();
				held.retain(|held| held["object"] != object);
				json!({ "success": true }).xok()
			}
			_ => Err(MetaRefusal::INVALID),
		}
	}

	/// `body` as Meta posts it to `product`'s hook, by
	/// <https://developers.facebook.com/docs/graph-api/webhooks/getting-started#validate-payloads>.
	pub fn delivery(product: &str, body: String) -> Request {
		let signature = digest_ext::to_hex(&HmacSha256::sign(
			Self::SECRET.as_bytes(),
			body.as_bytes(),
		));
		Request::post(format!("https://us.example.com/changes/hook/{product}"))
			.with_header_raw(
				"x-hub-signature-256",
				&format!("sha256={signature}"),
			)
			.with_body(body)
	}

	/// Meta asking after the address of `hook` is answered where it knows the
	/// secret the address was registered with, and refused where it does not,
	/// by
	/// <https://developers.facebook.com/docs/graph-api/webhooks/getting-started#verification-requests>.
	pub async fn check_handshake(hook: &ProductHook) -> Result {
		let known = hook.minted.get().await?.unwrap();
		for (token, is_known) in
			[(known.expose(), true), ("meatyhamhock", false)]
		{
			let (parts, _) = Request::get(format!(
				"https://us.example.com/changes/hook/{}",
				hook.hook.id()
			))
			.with_param("hub.mode", "subscribe")
			.with_param("hub.challenge", "1158201444")
			.with_param("hub.verify_token", token)
			.into_parts();
			let answer =
				hook.deliver(&parts, &default(), Timestamp::now()).await?;
			answer.is_some().xpect_eq(is_known);
			if let Some(answer) = answer {
				answer.text().await?.xpect_eq("1158201444");
			}
		}
		OK
	}
}

/// The router of `scene`, holding `templates/VendorThread.bsx` with its model
/// scripted to say again what it was told.
#[cfg(any(feature = "messenger", feature = "whatsapp"))]
pub(crate) async fn scripted_thread(scene: &MockScene) -> Result<AsyncEntity> {
	let tag = scene.feed("posts").await?.tag().clone();
	let router = tag
		.with_state::<AncestorQuery<Entity, With<Router>>, _>(
			|entity, routers| routers.get(entity).unwrap(),
		)
		.await?;
	let package = scene.world().with(PackageStore::get).await?;
	let thread = include_str!("../examples/templates/VendorThread.bsx")
		.replace("ModelStreamer{provider:OpenAi}", "MockPostStreamer");
	package
		.insert(&fwd_path!("templates/VendorThread.bsx"), thread)
		.await?;
	let router = scene.world().entity(router);
	router
		.insert(
			LinkedPackage::compile_documents(&scene.world(), &package).await?,
		)
		.await?;
	router.xok()
}
