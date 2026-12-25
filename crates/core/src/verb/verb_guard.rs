//! What stands before every verb: who may ask for it, and from where.
use crate::prelude::*;
use beet::prelude::*;

/// Middleware refusing a request from the network that nobody has vouched for.
///
/// A verb acts with its scene's own credentials, so one that came through a
/// listening server, loopback included, is answered `403` unless a middleware
/// said who is making it ([`Requester`]).
#[action]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_add = MiddlewareList::<Request, Response>::on_add::<Self>)]
pub async fn RefuseStrangers(
	cx: ActionContext<(Request, Next<Request, Response>)>,
) -> Result<Response> {
	let (request, next) = cx.input;
	if Requester::is_stranger(&request) {
		return Err(forbidden(
			"this came through a server and nobody has said who is asking",
		));
	}
	next.call(request).await
}

/// Middleware refusing an agent's call, for a route that is a person's alone.
#[action]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_add = MiddlewareList::<Request, Response>::on_add::<Self>)]
pub async fn RefuseAgents(
	cx: ActionContext<(Request, Next<Request, Response>)>,
) -> Result<Response> {
	let (request, next) = cx.input;
	if AgentCall::of(&request).is_some() {
		return Err(forbidden("this is no agent's to run"));
	}
	next.call(request).await
}

/// Middleware refusing a call the account's grant is known not to cover, before
/// anything is sent and before anybody is asked to consent to it.
///
/// A product signed in by no account, ie a site's, needs none.
#[action]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_add = MiddlewareList::<Request, Response>::on_add::<Self>)]
pub async fn RequireScopes(
	cx: ActionContext<(Request, Next<Request, Response>)>,
) -> Result<Response> {
	let route = cx.caller.clone();
	let (request, next) = cx.input;
	let verb = route.get_cloned::<Verb>().await?;
	let needed = route
		.with_state::<(VendorAccountQuery, AncestorQuery<&ProductScopes>), _>(
			move |entity, (accounts, scopes)| {
				let account = accounts.of(entity).ok()?.clone();
				let needs = scopes
					.get(entity)
					.ok()?
					.iter()
					.filter(|need| verb.name() == need.used_by)
					.cloned()
					.collect::<Vec<_>>();
				Some((account, needs))
			},
		)
		.await?;
	if let Some((account, needs)) = needed {
		for need in &needs {
			account.require(need).await?;
		}
	}
	next.call(request).await
}

pub(super) fn forbidden(why: &str) -> BevyError {
	HttpError::new(StatusCode::FORBIDDEN, why).into()
}
