//! [`VendorAccountError`]: what an account, rather than a product, refuses.
use crate::prelude::*;
use beet::prelude::*;

/// What stands between a product and its vendor, each saying how it is
/// settled.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum VendorAccountError {
	/// Run `accounts/login <account>`.
	#[error("`{account}` is signed out: run `accounts/login {account}`")]
	SignedOut { account: SmolStr },
	#[error(
		"`{account}` was not granted {}: run `accounts/login {account}`",
		list(missing.iter())
	)]
	ScopeMissing { account: SmolStr, missing: ScopeSet },
	/// Name one in the product's tag.
	#[error(
		"the account reaches several, so name one as the product's `tenant`: \
		 {}",
		list(reachable.iter().map(|tenant| &tenant.name))
	)]
	TenantAmbiguous { reachable: Vec<Tenant> },
	/// The tag names a tenant this grant does not reach, or it reaches none.
	#[error(
		"the account does not reach {}, only these: {}",
		declared.as_deref().unwrap_or("any tenant"),
		list(reachable.iter().map(|tenant| &tenant.name))
	)]
	TenantUnreachable {
		declared: Option<SmolStr>,
		reachable: Vec<Tenant>,
	},
	/// The store cannot lock or replace what a session that rolls needs.
	#[error(
		"{store} cannot hold a session that rolls, each use replacing the \
		 last: keep it in a store that locks, ie this machine's user store"
	)]
	SessionNotKept { store: SmolStr },
}

/// `names` as prose, ie `` `a`, `b` ``.
fn list(names: impl Iterator<Item = impl AsRef<str>>) -> String {
	let names = names
		.map(|name| format!("`{}`", name.as_ref()))
		.collect::<Vec<_>>();
	match names.is_empty() {
		true => "none".into(),
		false => names.join(", "),
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn says_what_settles_it() {
		VendorAccountError::SignedOut {
			account: "office".into(),
		}
		.to_string()
		.xpect_contains("accounts/login office");
		let tenant = |name: &str| Tenant {
			id: name.into(),
			name: name.into(),
		};
		VendorAccountError::TenantAmbiguous {
			reachable: vec![tenant("Acme"), tenant("Globex")],
		}
		.to_string()
		.xpect_contains("`Acme`, `Globex`");
		VendorAccountError::TenantUnreachable {
			declared: None,
			reachable: default(),
		}
		.to_string()
		.xpect_contains("any tenant")
		.xpect_contains("none");
	}
}
