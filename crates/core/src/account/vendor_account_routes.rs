//! [`VendorAccountRoutes`], the accounts of a scene seen, signed in and signed
//! out.
use crate::prelude::*;
use beet::prelude::*;

/// The `accounts/` routes, of every account the scene declares.
///
/// ```bsx
/// <Router>
/// 	<VendorAccountRoutes/>
/// </Router>
/// ```
///
/// - `accounts/list`, each account, what is held and what is wrong with it
/// - `accounts/check <name>`, who the vendor says it is
/// - `accounts/tenants <name>`, what a product's `tenant` may name
/// - `accounts/login <name> [--method]` and `accounts/logout <name>`
///
/// A key is pasted with Beet's `secrets/set`. None is an agent's, nor a
/// stranger's.
#[template]
pub fn VendorAccountRoutes() -> impl Bundle {
	children![
		(
			PathPartial::new("accounts/list"),
			AccountsList,
			RefuseAgents,
			RefuseStrangers
		),
		(
			PathPartial::new("accounts/check"),
			AccountsCheck,
			RefuseAgents,
			RefuseStrangers
		),
		(
			PathPartial::new("accounts/tenants"),
			AccountsTenants,
			RefuseAgents,
			RefuseStrangers
		),
		(
			PathPartial::new("accounts/login"),
			AccountsLogin,
			RefuseAgents,
			RefuseStrangers
		),
		(
			PathPartial::new("accounts/logout"),
			AccountsLogout,
			RefuseAgents,
			RefuseStrangers
		),
	]
}

/// One account, as `accounts/list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VendorAccountReport {
	pub name: SmolStr,
	pub vendor: SmolStr,
	/// `None` where it could not be read.
	pub state: Option<VendorAccountState>,
	/// What its user should do about it, ie sign in again before it lapses.
	pub warning: Option<String>,
}

/// Every account declared, and what is held for it. Asks no vendor.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountsList(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let mut accounts = cx
		.caller
		.world()
		.with_state::<VendorAccountQuery, _>(|accounts| {
			accounts
				.iter()
				.map(|(_, account)| account.clone())
				.collect::<Vec<_>>()
		})
		.await;
	accounts.sort_by(|left, right| left.name().cmp(right.name()));
	let mut reports = Vec::new();
	for account in &accounts {
		reports.push(VendorAccountReport::new(account).await);
	}
	MediaBytes::serialize(MediaType::Json, &reports)
}

/// Ask the vendor who an account is, proving its credential works.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountsCheck(
	/// The account's name, as `accounts/list` shows it.
	#[param(path)]
	name: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let (account, _) = declared(&cx.caller, name).await?;
	MediaBytes::serialize(MediaType::Json, &account.check().await?)
}

/// What an account reaches that a product must choose among.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountsTenants(
	/// The account's name, as `accounts/list` shows it.
	#[param(path)]
	name: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let (account, _) = declared(&cx.caller, name).await?;
	MediaBytes::serialize(MediaType::Json, &account.tenants().await?)
}

/// Sign a person in to an account, asking for what the scene's products use of
/// it and no more.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountsLogin(
	/// The account's name, as `accounts/list` shows it.
	#[param(path)]
	name: SmolStr,
	/// `loopback`, `device-grant` or `pasted-redirect`, the account's first by
	/// default.
	#[param]
	method: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let (account, scopes) = declared(&cx.caller, name).await?;
	let method = match method {
		Some(method) => SignInMethod::parse(&method)?,
		// one that signs nobody in says so itself
		None => account.sign_in_method().unwrap_or(SignInMethod::Loopback),
	};
	let state = account.sign_in(cx.caller.world(), scopes, method).await?;
	MediaBytes::serialize(MediaType::Json, &state)
}

/// Forget an account's session, ending the grant where the vendor can.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn AccountsLogout(
	/// The account's name, as `accounts/list` shows it.
	#[param(path)]
	name: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let (account, _) = declared(&cx.caller, name).await?;
	match account.sign_out().await? {
		VendorSignOut::Revoked => {
			"signed out, and the vendor ended the grant".to_string()
		}
		VendorSignOut::ForgottenOnly { page: Some(page) } => {
			format!("signed out here, the grant still open: end it at {page}")
		}
		VendorSignOut::ForgottenOnly { page: None } => {
			"signed out here, the grant still open: end it in the vendor's own \
			 settings"
				.to_string()
		}
	}
	.xmap(|said| MediaBytes::new_text(&said))
	.xok()
}

impl VendorAccountReport {
	/// How near its end a session is warned of.
	const NEAR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

	async fn new(account: &VendorAccount) -> Self {
		let (state, warning) = match account.state().await {
			Ok(state) => {
				let warning =
					Self::warning(account.name(), &state, Timestamp::now());
				(Some(state), warning)
			}
			Err(err) => (None, Some(err.to_string())),
		};
		Self {
			name: account.name().into(),
			vendor: account.vendor().into(),
			state,
			warning,
		}
	}

	fn warning(
		name: &str,
		state: &VendorAccountState,
		now: Timestamp,
	) -> Option<String> {
		let VendorAccountState::SignedIn {
			idle_until,
			ends_at,
			..
		} = state
		else {
			return None;
		};
		let is_near = |until: &Timestamp| *until < now + Self::NEAR;
		match (ends_at.filter(is_near), idle_until.filter(is_near)) {
			// using it is no help
			(Some(end), _) => format!(
				"its session ends at {} however much it is used: run \
				 `accounts/login {name}`",
				end.format_iso8601_secs()
			)
			.xsome(),
			(None, Some(until)) => format!(
				"unused, its session ends at {}: use it, or run \
				 `accounts/login {name}`",
				until.format_iso8601_secs()
			)
			.xsome(),
			(None, None) => None,
		}
	}
}

/// The account of this name, and the scopes its products need together.
async fn declared(
	caller: &AsyncEntity,
	name: SmolStr,
) -> Result<(VendorAccount, ScopeSet)> {
	caller
		.world()
		.with_state::<VendorAccountQuery, _>(move |accounts| {
			let (entity, account) = accounts.by_name(&name)?;
			(account.clone(), accounts.scopes(entity)).xok()
		})
		.await
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn warns_of_a_session_near_its_end() {
		let now = Timestamp::from_secs(1_000_000);
		let after =
			|days: u64| Some(now + Duration::from_secs(days * 24 * 60 * 60));
		let warning = |idle_until, ends_at| {
			VendorAccountReport::warning(
				"office",
				&VendorAccountState::SignedIn {
					granted: None,
					facts: default(),
					signed_in_at: now,
					idle_until,
					ends_at,
				},
				now,
			)
		};
		warning(after(3), None)
			.unwrap()
			.xpect_contains("unused, its session ends")
			.xpect_contains("accounts/login office");
		warning(after(60), None).xpect_none();
		// one that ends whether it is used or not
		warning(after(60), after(3))
			.unwrap()
			.xpect_contains("however much it is used")
			.xpect_contains("accounts/login office");
		warning(None, after(60)).xpect_none();
	}

	/// The scene's own, asked in process and by nobody else.
	#[beet::test]
	async fn lists_for_its_user_alone() {
		let mut world = (AsyncPlugin, RouterPlugin).into_world();
		let router = world.spawn(Router::with_defaults()).id();
		world.spawn((
			ChildOf(router),
			PathPartial::new("accounts/list"),
			AccountsList,
			RefuseAgents,
			RefuseStrangers,
		));
		let mut ask =
			async |request| world.entity_mut(router).exchange(request).await;
		ask(Request::get("accounts/list"))
			.await
			.text()
			.await
			.unwrap()
			.xpect_eq("[]");
		ask(Arrival::now().stamp(Request::get("accounts/list")))
			.await
			.status()
			.xpect_eq(StatusCode::FORBIDDEN);
	}
}
