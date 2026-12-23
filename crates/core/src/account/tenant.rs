//! [`Tenant`], one of the several things a grant may reach, and how a request
//! names it.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// One thing a grant reaches, ie a Xero organization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct Tenant {
	pub id: SmolStr,
	pub name: SmolStr,
}

/// The tenant a product works in, resolved by the first request that needs it
/// and once for all its clones.
#[derive(Clone)]
pub struct TenantRef {
	account: VendorAccount,
	declared: Option<SmolStr>,
	/// Never held across the call that answers it: two first requests at once
	/// may both ask, to the same answer.
	answer: Arc<Mutex<Option<Tenant>>>,
}

/// Where a request names its tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TenantPlacement {
	/// A header holding its id, ie `xero-tenant-id`.
	Header(SmolStr),
	/// Its id as a path segment between the client's base and the request's
	/// path, after `before`, ie QuickBooks' `company`.
	Path { before: SmolStr },
	/// Its id is itself the base url, ie MYOB's company file.
	Base,
}

/// Naming a tenant in every request of an [`ApiClient`].
pub trait ApiClientTenantExt: Sized {
	/// Name `tenant` in every request as `placement` says, resolving it as the
	/// first is sent.
	fn with_tenant(self, tenant: TenantRef, placement: TenantPlacement)
	-> Self;
}

impl ApiClientTenantExt for ApiClient {
	fn with_tenant(
		self,
		tenant: TenantRef,
		placement: TenantPlacement,
	) -> Self {
		self.with_shaper(Arc::new(move |request| {
			let (tenant, placement) = (tenant.clone(), placement.clone());
			Box::pin(async move {
				placement.place(request, &tenant.get().await?.id)
			})
		}))
	}
}

impl TenantRef {
	/// The tenant of `account` that `declared` names by id or name, or the only
	/// one there is.
	pub fn new(account: VendorAccount, declared: Option<SmolStr>) -> Self {
		Self {
			account,
			declared,
			answer: default(),
		}
	}

	/// # Errors
	/// Errors as [`VendorAccount::tenant`] does, asking again the next time.
	pub async fn get(&self) -> Result<Tenant> {
		let held = self.answer().clone();
		if let Some(tenant) = held {
			return tenant.xok();
		}
		let tenant = self.account.tenant(self.declared.as_deref()).await?;
		*self.answer() = Some(tenant.clone());
		tenant.xok()
	}

	fn answer(&self) -> std::sync::MutexGuard<'_, Option<Tenant>> {
		self.answer.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

impl core::fmt::Debug for TenantRef {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("TenantRef")
			.field("account", &self.account.name())
			.field("declared", &self.declared)
			.finish_non_exhaustive()
	}
}

impl Tenant {
	/// The one of `reachable` that `declared` names, by id before name, or the
	/// only one there is.
	pub(super) fn choose(
		reachable: Vec<Self>,
		declared: Option<&str>,
	) -> Result<Self, VendorAccountError> {
		let mut named = match declared {
			None => reachable.clone(),
			Some(declared) => {
				let by = |matches: fn(&Self) -> &SmolStr| {
					reachable
						.iter()
						.filter(|tenant| matches(tenant) == declared)
						.cloned()
						.collect::<Vec<_>>()
				};
				match by(|tenant| &tenant.id) {
					named if named.is_empty() => by(|tenant| &tenant.name),
					named => named,
				}
			}
		};
		match named.len() {
			1 => Ok(named.remove(0)),
			0 => Err(VendorAccountError::TenantUnreachable {
				declared: declared.map(SmolStr::new),
				reachable,
			}),
			_ => Err(VendorAccountError::TenantAmbiguous { reachable: named }),
		}
	}
}

impl TenantPlacement {
	/// `request` naming the tenant `id`.
	fn place(&self, mut request: ApiRequest, id: &str) -> Result<ApiRequest> {
		match self {
			Self::Header(name) => {
				if id.contains(char::is_control) {
					bevybail!("a tenant's id is one line of text");
				}
				request.request.headers_mut().set_raw(name, id);
			}
			Self::Path { before } => {
				if id.is_empty() || id.contains('/') || id.starts_with('.') {
					bevybail!("`{id}` is no tenant's id for a path");
				}
				let path = request.base.path_mut();
				path.push(before.clone());
				path.push(id.into());
			}
			Self::Base => {
				// it is handed the credential, so never over a plain connection
				if !id.starts_with("https://") {
					bevybail!("the tenant `{id}` is no https address");
				}
				request.base = Url::parse(id)?;
			}
		}
		request.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn tenant(id: &str, name: &str) -> Tenant {
		Tenant {
			id: id.into(),
			name: name.into(),
		}
	}

	#[beet::test]
	fn chooses_by_id_then_name() {
		let both = || vec![tenant("1", "Acme"), tenant("2", "Globex")];
		Tenant::choose(both(), Some("2"))
			.unwrap()
			.xpect_eq(tenant("2", "Globex"));
		Tenant::choose(both(), Some("Acme"))
			.unwrap()
			.xpect_eq(tenant("1", "Acme"));
		// the only one needs no name
		Tenant::choose(vec![tenant("1", "Acme")], None)
			.unwrap()
			.xpect_eq(tenant("1", "Acme"));
		Tenant::choose(both(), None).unwrap_err().xpect_eq(
			VendorAccountError::TenantAmbiguous { reachable: both() },
		);
		Tenant::choose(both(), Some("Initech"))
			.unwrap_err()
			.xpect_eq(VendorAccountError::TenantUnreachable {
				declared: Some("Initech".into()),
				reachable: both(),
			});
		// two of one name are never guessed between
		let twins = || vec![tenant("1", "Acme"), tenant("2", "Acme")];
		Tenant::choose(twins(), Some("Acme")).unwrap_err().xpect_eq(
			VendorAccountError::TenantAmbiguous { reachable: twins() },
		);
	}

	#[beet::test]
	fn places_a_tenant() {
		let place = |placement: TenantPlacement, id: &str| {
			placement.place(
				ApiRequest {
					base: Url::parse("https://api.beet.example/v3").unwrap(),
					request: Request::get("invoices"),
				},
				id,
			)
		};
		place(TenantPlacement::Header("tenant-id".into()), "42")
			.unwrap()
			.request
			.headers()
			.first_raw("tenant-id")
			.xpect_eq(Some("42"));
		let company = || TenantPlacement::Path {
			before: "company".into(),
		};
		place(company(), "42")
			.unwrap()
			.base
			.to_string()
			.xpect_eq("https://api.beet.example/v3/company/42");
		place(company(), "../admin").is_err().xpect_true();
		place(TenantPlacement::Base, "https://file.beet.example/42")
			.unwrap()
			.base
			.to_string()
			.xpect_eq("https://file.beet.example/42");
		place(TenantPlacement::Base, "http://file.beet.example/42")
			.is_err()
			.xpect_true();
	}
}
