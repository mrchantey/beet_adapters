//! [`WriteTries`], a write made again of a file that moved on.
use beet::prelude::*;

/// How often one write was asked for, each time by the file as it was just
/// read.
pub(crate) struct WriteTries<'a> {
	pub product: &'static str,
	/// The file, as an error names it.
	pub file: &'a str,
	/// The revision whoever asked holds the write to.
	pub named: Option<&'a str>,
	pub count: usize,
}

impl<'a> WriteTries<'a> {
	const MOST: usize = 3;

	pub fn new(
		product: &'static str,
		file: &'a str,
		named: Option<&'a str>,
	) -> Self {
		Self {
			product,
			file,
			named,
			count: 1,
		}
	}

	/// Go on where a write was refused because the file moved on from the
	/// revision it was `held` to, which Google answers as it does a request
	/// that is wrong. `now` reads the revision it is at.
	///
	/// # Errors
	/// Errors with `err` where it was not, or has been tried enough, and with
	/// [`ApiFailureKind::Conflict`] where the revision was named.
	pub async fn or_moved(
		&mut self,
		held: Option<&SmolStr>,
		err: BevyError,
		now: impl Future<Output = Result<Option<SmolStr>>>,
	) -> Result {
		// told by its status, a reply that does not read being of a write done
		let is_refused = err
			.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.status == 400);
		if !is_refused || self.count >= Self::MOST {
			return Err(err);
		}
		self.count += 1;
		match now.await {
			Ok(now) if now.as_ref() == held => Err(err),
			Ok(_) if self.named.is_some() => Err(ApiError {
				product: self.product.into(),
				action: "write".into(),
				failure: ApiFailure::new(
					ApiFailureKind::Conflict,
					format!(
						"`{}` changed since that revision, or it is over a \
						 day old: read it again",
						self.file
					),
				),
			}
			.into()),
			Ok(_) => OK,
			Err(_) => Err(err),
		}
	}
}
