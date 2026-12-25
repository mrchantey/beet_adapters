//! [`MockTransport`], what stands in for the network.
use super::*;
use crate::prelude::*;
use beet::exports::bevy::ecs::lifecycle::HookContext;
use beet::exports::bevy::ecs::world::DeferredWorld;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// Stands in for the network beneath the entity it is inserted on, its
/// account's token endpoint included, so a test spawns the very scene a user
/// would write.
#[derive(Clone, Component)]
#[component(on_insert = MockTransport::on_insert)]
pub struct MockTransport {
	mock: Arc<dyn VendorMock>,
	/// What the secrets of a scene hold, by name, where the vendor's need a
	/// shape.
	pub(super) secrets: BTreeMap<SmolStr, SmolStr>,
	/// What the sessions of a scene's accounts say of themselves.
	pub(super) facts: BTreeMap<SmolStr, SmolStr>,
	/// What its token endpoint says it grants, `None` where it does not say.
	scope: Option<SmolStr>,
	/// Where a token is asked for by a call of the vendor's own.
	trade: Option<SmolStr>,
	state: Arc<Mutex<MockState>>,
}

/// `action` is a GraphQL operation's name, `token` for a call to the vendor's
/// token endpoint, and empty for any other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockCall {
	pub action: SmolStr,
	pub method: SmolStr,
	pub path: SmolStr,
	pub body: Bytes,
}

impl MockTransport {
	/// What every invented credential begins with, so one that leaks is
	/// recognized.
	pub const CREDENTIAL: &'static str = "mock-credential-";
	/// What a [`MockFault::Malformed`] reply holds, which no error may quote.
	pub(super) const MALFORMED: &'static str = "mock-malformed-reply";

	pub fn new(mock: impl VendorMock) -> Self {
		Self {
			mock: Arc::new(mock),
			secrets: default(),
			facts: default(),
			scope: default(),
			trade: default(),
			state: default(),
		}
	}

	/// The value of a secret whose shape matters, ie a webhook's `whsec_` key.
	/// Any other is invented.
	pub fn with_secret(
		mut self,
		name: impl Into<SmolStr>,
		value: impl Into<SmolStr>,
	) -> Self {
		self.secrets.insert(name.into(), value.into());
		self
	}

	/// What a sign in at this vendor tells beside its tokens, ie QuickBooks'
	/// `realmId`.
	pub fn with_fact(
		mut self,
		name: impl Into<SmolStr>,
		value: impl Into<SmolStr>,
	) -> Self {
		self.facts.insert(name.into(), value.into());
		self
	}

	/// What the vendor's token endpoint says a client was granted, scopes
	/// between spaces, by which [`VendorAccount::require`] refuses the rest.
	pub fn with_scope(mut self, scope: impl Into<SmolStr>) -> Self {
		self.scope = Some(scope.into());
		self
	}

	/// The path a [`TokenTrade`] asks, which the mock answers itself, however
	/// like an OAuth token endpoint it is asked. As at one a token asked for
	/// there is counted, and no [`MockFault`] is met.
	pub fn with_trade(mut self, path: impl Into<SmolStr>) -> Self {
		self.trade = Some(path.into());
		self
	}

	pub fn transport(&self) -> ApiTransport {
		let this = self.clone();
		Arc::new(move |request| {
			let this = this.clone();
			Box::pin(async move { this.answer(request).await })
		})
	}

	/// Run `test` with `scene` running over this mock, every account in it
	/// signed in with an invented credential and an in-memory table store its
	/// package's.
	///
	/// # Errors
	/// Errors as `test` does, or where the scene does not parse or holds a tag
	/// nothing registers.
	pub async fn run<T, Fut>(
		self,
		scene: &str,
		test: impl 'static + FnOnce(MockScene) -> Fut,
	) -> Result<T>
	where
		T: 'static,
		Fut: 'static + Future<Output = Result<T>>,
	{
		MockScene::run(self, scene, test).await
	}

	pub fn happen(&self, event: MockEvent) { self.mock.happen(event); }

	/// Meet the next request with this. A call for a token never meets one.
	pub fn fail_next(&self, fault: MockFault) { self.fail_after(0, fault); }

	/// Let `passed` requests by, and meet the one after with `fault`, counted
	/// from the last fault asked for.
	pub fn fail_after(&self, passed: usize, fault: MockFault) {
		self.state()
			.faults
			.push_back(WaitingFault { passed, fault });
	}

	/// Every request so far, as each stood before it was authorized.
	pub fn calls(&self) -> Vec<MockCall> { self.state().calls.clone() }

	/// Add the adapter's plugin.
	pub(super) fn install(&self, app: &mut App) { self.mock.install(app); }

	/// Answer what no adapter asked for, ie a page's own refresh, which meets no
	/// fault and is no call.
	pub(super) async fn answer_unasked(
		&self,
		request: Request,
	) -> Result<Response> {
		self.mock.answer(request).await
	}

	/// Forget the faults still waiting, answering what became of those asked
	/// for since the last time.
	pub(super) fn settle_faults(&self) -> MetFaults {
		let mut state = self.state();
		state.faults.clear();
		core::mem::take(&mut state.met)
	}

	/// Whether `text` holds a credential of a scene's.
	pub(super) fn is_credential_in(&self, text: &str) -> bool {
		text.contains(Self::CREDENTIAL)
			|| self
				.secrets
				.values()
				.any(|secret| text.contains(secret.as_str()))
	}

	fn on_insert(mut world: DeferredWorld, cx: HookContext) {
		let Some(this) = world.get::<Self>(cx.entity) else {
			return;
		};
		let transport = VendorTransport(this.transport());
		world.commands().entity(cx.entity).insert(transport);
	}

	fn state(&self) -> MutexGuard<'_, MockState> {
		self.state.lock().unwrap_or_else(PoisonError::into_inner)
	}

	async fn answer(&self, mut request: Request) -> Result<Response> {
		// 1. the request, its body read whole and all else of it kept, ie
		// whether its redirects are followed
		let body = core::mem::take(&mut request.body).into_bytes().await?;
		request.body = body.clone().into();
		let parts = request.request_parts().clone();
		// 2. a token, answered as the vendor does, else as RFC 6749 has it
		if self.trade.as_deref() == Some(&*self.call(&parts, &body).path) {
			self.state().calls.push(MockCall {
				action: MockToken::ACTION.into(),
				body: default(),
				..self.call(&parts, &body)
			});
			return self.mock.answer(request).await;
		}
		if MockToken::is_asked(&parts, &body) {
			let count = {
				let mut state = self.state();
				state.tokens += 1;
				state.calls.push(MockCall {
					action: MockToken::ACTION.into(),
					body: default(),
					..self.call(&parts, &body)
				});
				state.tokens
			};
			return MockToken::answer(count, self.scope.as_ref());
		}
		// 3. the fault it meets
		let fault = {
			let mut state = self.state();
			state.calls.push(self.call(&parts, &body));
			state.next_fault()
		};
		let url = parts.url().to_string();
		match fault {
			None => self.mock.answer(request).await,
			Some(MockFault::Refuse(refusal)) => {
				match self.mock.refuse(&request, refusal) {
					Some(response) => {
						self.state().met.met += 1;
						response.xok()
					}
					None => {
						self.state().met.never_given = true;
						self.mock.answer(request).await
					}
				}
			}
			Some(MockFault::LoseReply) => {
				self.state().met.met += 1;
				self.mock.answer(request).await?;
				// quoting its url, as a transport may
				Err(bevyhow!("the connection to {url} closed"))
			}
			Some(MockFault::Malformed) => {
				self.state().met.met += 1;
				self.mock.answer(request).await?;
				Response::ok_body(
					format!("<html>{}</html>", Self::MALFORMED),
					MediaType::Json,
				)
				.xok()
			}
		}
	}

	/// What was asked, nothing of a credential in it.
	fn call(&self, parts: &RequestParts, body: &Bytes) -> MockCall {
		let path = parts
			.url()
			.path()
			.iter()
			.filter(|segment| !self.is_credential_in(segment))
			.map(ToString::to_string)
			.collect::<Vec<_>>()
			.join("/");
		let action = serde_json::from_slice::<serde_json::Value>(body)
			.ok()
			.and_then(|body| {
				body.get("operationName")?.as_str().map(SmolStr::new)
			})
			.unwrap_or_default();
		let is_clean = core::str::from_utf8(body)
			.map_or(true, |text| !self.is_credential_in(text));
		MockCall {
			action,
			method: parts.method().as_str().into(),
			path: format!("/{path}").into(),
			body: match is_clean {
				true => body.clone(),
				false => default(),
			},
		}
	}
}

impl core::fmt::Debug for MockTransport {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("MockTransport")
			.field("calls", &self.state().calls.len())
			.finish_non_exhaustive()
	}
}

/// What every clone of a mock shares.
#[derive(Default)]
struct MockState {
	faults: VecDeque<WaitingFault>,
	met: MetFaults,
	calls: Vec<MockCall>,
	/// How many tokens were given.
	tokens: usize,
}

/// A fault, and how many requests it lets by.
struct WaitingFault {
	passed: usize,
	fault: MockFault,
}

/// What became of the faults asked for.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct MetFaults {
	/// How many a request met.
	pub met: usize,
	/// Whether one was a refusal the vendor never gives.
	pub never_given: bool,
}

impl MockState {
	/// The fault the request at hand meets.
	fn next_fault(&mut self) -> Option<MockFault> {
		let next = self.faults.front_mut()?;
		match next.passed {
			0 => self.faults.pop_front().map(|waiting| waiting.fault),
			_ => {
				next.passed -= 1;
				None
			}
		}
	}
}

/// A vendor's token endpoint, the same for every vendor that follows RFC 6749.
struct MockToken;

impl MockToken {
	const ACTION: &'static str = "token";

	/// Whether a request asks for a token, in its address, or in its `body` as a
	/// form or as json.
	fn is_asked(parts: &RequestParts, body: &Bytes) -> bool {
		if parts.get_param("grant_type").is_some() {
			return true;
		}
		let Ok(body) = core::str::from_utf8(body) else {
			return false;
		};
		body.split('&')
			.any(|field| field.starts_with("grant_type="))
			|| serde_json::from_str::<serde_json::Value>(body)
				.is_ok_and(|body| body.get("grant_type").is_some())
	}

	/// By [RFC 6749](https://www.rfc-editor.org/rfc/rfc6749#section-5.1), whose
	/// `scope` is left out where it is as asked.
	fn answer(count: usize, scope: Option<&SmolStr>) -> Result<Response> {
		let mut answer = serde_json::json!({
			"access_token":
				format!("{}access-{count}", MockTransport::CREDENTIAL),
			"refresh_token":
				format!("{}refresh-{count}", MockTransport::CREDENTIAL),
			"token_type": "Bearer",
			"expires_in": 3600,
		});
		if let Some(scope) = scope {
			answer["scope"] = scope.as_str().into();
		}
		Response::with_json(&answer)
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use beet::exports::futures_lite::FutureExt;

	/// Answers how many requests it has had.
	#[derive(Default)]
	struct Counter(Mutex<usize>);

	impl VendorMock for Counter {
		fn install(&self, _: &mut App) {}
		fn answer(&self, _: Request) -> SendBoxedFuture<Result<Response>> {
			let count = {
				let mut count = self.0.lock().unwrap();
				*count += 1;
				*count
			};
			Box::pin(async move { Response::with_json(&count) })
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			(refusal == MockRefusal::Forbidden)
				.then(|| Response::from_status(StatusCode::FORBIDDEN))
		}
		fn happen(&self, _: MockEvent) {}
	}

	async fn ask(mock: &MockTransport, request: Request) -> Result<Response> {
		mock.transport()(request).await
	}

	fn get(path: &str) -> Request {
		Request::get(format!("https://api.example.com/{path}"))
	}

	/// An assertion that fails in a scene ends its test there and then.
	#[beet::test]
	async fn raises_a_failed_assertion() {
		let fails = MockTransport::new(Counter::default()).run(
			"<Entity/>",
			|_| async {
				1.xpect_eq(2);
				OK
			},
		);
		std::panic::AssertUnwindSafe(fails)
			.catch_unwind()
			.await
			.is_err()
			.xpect_true();
	}

	/// A trade is the mock's to answer, though its form is one of OAuth's.
	#[beet::test]
	async fn leaves_a_trade_to_the_mock() {
		let mock = MockTransport::new(Counter::default()).with_trade("/login");
		mock.fail_next(MockFault::LoseReply);
		let form = "grant_type=password&username=ann";
		let post = |path: &str| {
			Request::post(format!("https://api.example.com/{path}"))
				.with_body(form)
		};
		ask(&mock, post("login"))
			.await
			.unwrap()
			.json::<usize>()
			.await
			.unwrap()
			.xpect_eq(1);
		// any other place is an OAuth endpoint, which this transport answers
		ask(&mock, post("token"))
			.await
			.unwrap()
			.text()
			.await
			.unwrap()
			.xpect_contains("access_token");
		mock.calls()
			.iter()
			.all(|call| call.action == MockToken::ACTION)
			.xpect_true();
	}

	#[beet::test]
	async fn meets_the_next_request() {
		let mock = MockTransport::new(Counter::default());
		mock.fail_next(MockFault::Refuse(MockRefusal::Forbidden));
		mock.fail_next(MockFault::LoseReply);
		mock.fail_after(1, MockFault::Malformed);
		// refused, so it did not happen
		ask(&mock, get("a"))
			.await
			.unwrap()
			.status()
			.xpect_eq(StatusCode::FORBIDDEN);
		// done, and its reply lost
		ask(&mock, get("b")).await.xpect_err();
		ask(&mock, get("c"))
			.await
			.unwrap()
			.json::<usize>()
			.await
			.unwrap()
			.xpect_eq(2);
		ask(&mock, get("d"))
			.await
			.unwrap()
			.text()
			.await
			.unwrap()
			.xpect_contains(MockTransport::MALFORMED);
		mock.settle_faults().met.xpect_eq(3);
		mock.calls()
			.iter()
			.map(|call| call.path.to_string())
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				"/a".to_string(),
				"/b".into(),
				"/c".into(),
				"/d".into(),
			]);
	}

	/// One the vendor never gives is answered as if nothing was asked.
	#[beet::test]
	async fn skips_what_is_never_given() {
		let mock = MockTransport::new(Counter::default());
		mock.fail_next(MockFault::Refuse(MockRefusal::QuotaSpent));
		ask(&mock, get("a"))
			.await
			.unwrap()
			.status()
			.xpect_eq(StatusCode::OK);
		mock.settle_faults().never_given.xpect_true();
	}

	/// A token is given whatever fault waits, and a call holds no credential.
	#[beet::test]
	async fn hands_out_tokens() {
		let mock = MockTransport::new(Counter::default());
		mock.fail_next(MockFault::LoseReply);
		let token = Request::post("https://api.example.com/token")
			.with_body("grant_type=refresh_token&refresh_token=1");
		ask(&mock, token)
			.await
			.unwrap()
			.text()
			.await
			.unwrap()
			.xpect_contains(MockTransport::CREDENTIAL);
		let key = MockTransport::CREDENTIAL;
		ask(&mock, get(&format!("bot{key}1/getMe")))
			.await
			.unwrap_err();
		let calls = mock.calls();
		calls[0].action.as_str().xpect_eq("token");
		calls[1].path.as_str().xpect_eq("/getMe");
	}

	/// A vendor may read the grant in the address, its secrets in the form.
	#[beet::test]
	async fn hands_a_token_to_a_grant_in_the_address() {
		let mock = MockTransport::new(Counter::default());
		let token = Request::post("https://api.example.com/token")
			.with_param("grant_type", "refresh_token")
			.with_body("client_id=1");
		ask(&mock, token)
			.await
			.unwrap()
			.text()
			.await
			.unwrap()
			.xpect_contains(MockTransport::CREDENTIAL);
		mock.calls()[0].action.as_str().xpect_eq("token");
	}
}
