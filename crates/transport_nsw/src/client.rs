//! [`TransportNswClient`], the requests every part of the adapter makes.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The Trip Planner APIs, reached with one key.
#[derive(Clone, Component)]
pub struct TransportNswClient {
	pub(crate) api: ApiClient,
	/// The ids of the stops whose alerts are watched, every alert where there
	/// are none.
	pub(crate) watched: Vec<SmolStr>,
}

impl ProductProvider for TransportNswClient {
	fn id(&self) -> &'static str { TransportNsw::ID }
	fn describe(&self) -> String { "transport_nsw".into() }
}

impl TransportNswClient {
	/// The [plan](https://opendata.transport.nsw.gov.au/developers/api-basics)
	/// a key begins with, of 60,000 requests a day too.
	pub(crate) const PACE: Pace = Pace {
		per_second: 5,
		..Pace::UNLIMITED
	};

	/// What `path` answers, asked in the format the manual describes.
	pub(crate) async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &'static str,
		params: &[(&str, &str)],
	) -> Result<T> {
		let mut request = Request::get(path)
			.with_param("outputFormat", "rapidJSON")
			.with_param("coordOutputFormat", "EPSG:4326");
		for (name, value) in params {
			request = request.with_param(name, value);
		}
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<T>()
	}

	pub(crate) fn error(
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: TransportNsw::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// `list` where the reply has one. The manual shows none without it, so one
	/// left out is no answer, and never that there is nothing.
	pub(crate) fn listed<T>(
		action: &'static str,
		list: Option<Vec<T>>,
	) -> Result<Vec<T>> {
		list.ok_or_else(|| {
			Self::error(
				action,
				ApiFailureKind::Invalid,
				"the answer lists nothing, not even that there is nothing: ask \
				 again, or with another place or time",
			)
		})
	}

	/// The time `text` tells.
	///
	/// # Errors
	/// Errors where it names no zone, a time read ten hours out being worse
	/// than none.
	pub(crate) fn time(
		action: &'static str,
		text: &str,
	) -> Result<TransportTime> {
		Timestamp::parse_rfc3339(text)
			.map(TransportTime)
			.ok_or_else(|| {
				Self::error(
					action,
					ApiFailureKind::Invalid,
					"a time in the answer names no zone, so it was not read",
				)
			})
	}

	/// The moment its two times tell, `None` where nothing is planned.
	pub(crate) fn moment(
		action: &'static str,
		planned: Option<&str>,
		estimated: Option<&str>,
	) -> Result<Option<TransportMoment>> {
		let read = |text: Option<&str>| {
			text.filter(|text| !text.trim().is_empty())
				.map(|text| Self::time(action, text))
				.transpose()
		};
		let estimated = read(estimated)?;
		read(planned)?
			.map(|planned| TransportMoment { planned, estimated })
			.xok()
	}
}
