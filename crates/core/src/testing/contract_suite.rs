//! [`ContractSuite`], a contract's own suite.
use super::*;
use crate::prelude::*;

/// A contract's suite, run by each product that lands it.
///
/// Written with [`ContractChecks`], which holds the nine checks: a suite says
/// only which methods read, which act and what each ability changes.
pub trait ContractSuite: Contract {
	/// The ids of what the mock holds, a plain struct of the contract's id
	/// types, every field documented, ie [`TaskMockIds`].
	type MockIds;
	/// # Errors
	/// Errors with the first check that fails, saying what was expected.
	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply;
}
