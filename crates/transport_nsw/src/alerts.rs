//! What is wrong on the network: listed, read and watched.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The alerts in force on a day, ie trackwork, a delay or a stop moved, the
/// last changed first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TransportNswAlerts(
	/// Of one stop alone, by its id or a name that it matches best.
	#[param]
	stop: Option<SmolStr>,
	/// The day, ie `2026-12-24`, today by default. Alerts since ended are
	/// never listed.
	#[param]
	day: Option<Date>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<TransportNswClient>(&cx.caller).await?;
	let stop = match stop {
		Some(stop) => match client.find(&stop).await? {
			TransportFound {
				end: TransportEnd::Stop(id),
				..
			} => Some(id),
			TransportFound { name, .. } => bevybail!("`{name}` is no stop"),
		},
		None => None,
	};
	let alerts = client.alerts(stop.as_deref(), day).await?;
	MediaBytes::serialize(MediaType::Json, &alerts)
}

/// One alert in force today, `null` where it is over.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TransportNswAlert(
	/// The alert's id, as `transport_nsw/alerts` lists it.
	#[param(path)]
	alert: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let found = ProductMount::own_of::<TransportNswClient>(&cx.caller)
		.await?
		.alerts(None, None)
		.await?
		.into_iter()
		.find(|told| told.id == alert);
	MediaBytes::serialize(MediaType::Json, &found)
}

/// Something wrong, or about to be.
#[derive(Debug, Clone, PartialEq, Eq, Reflect, Serialize, Deserialize)]
pub struct TransportAlert {
	/// A digest of its address, or of its title where it has none, Transport
	/// for NSW documenting no id.
	pub id: SmolStr,
	pub title: String,
	/// Where more is said of it.
	pub url: Option<String>,
	pub modified: Option<TransportTime>,
	/// What the lines it affects are called, as far as they are told.
	pub lines: Vec<SmolStr>,
	/// What the stops it affects are called, as far as they are told.
	pub stops: Vec<SmolStr>,
}

impl TransportAlert {
	/// `None` for one that says nothing.
	pub(crate) fn read(info: WireInfo) -> Option<Self> {
		let said = |text: Option<String>| {
			text.map(|text| text.trim().to_string())
				.filter(|text| !text.is_empty())
		};
		let (title, url) = (said(info.subtitle), said(info.url));
		let named = url.as_ref().or(title.as_ref())?;
		let affected = info.affected.unwrap_or_default();
		Self {
			id: format!("{:016x}", digest_ext::stable_u64(named.as_bytes()))
				.into(),
			title: title.unwrap_or_default(),
			// nobody misses a train by it, so one that does not read is none
			modified: info
				.timestamps
				.and_then(|times| times.last_modification)
				.and_then(|text| Timestamp::parse_rfc3339(&text))
				.map(TransportTime),
			lines: affected
				.lines
				.into_iter()
				.flatten()
				.filter_map(|line| line.line())
				.collect(),
			stops: affected
				.stops
				.into_iter()
				.flatten()
				.filter_map(|stop| stop.name.or(stop.disassembled_name))
				.collect(),
			url,
		}
		.xsome()
	}
}

impl TransportNswClient {
	pub(crate) const ALERTS: &'static str = "alerts";
	/// Often enough for somebody about to leave, and 288 requests a day of the
	/// 60,000 for each stop watched.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);

	/// The alerts in force on `day`, or today, of the stop of this id or of
	/// them all.
	pub async fn alerts(
		&self,
		stop: Option<&str>,
		day: Option<Date>,
	) -> Result<Vec<TransportAlert>> {
		const ACTION: &str = "list alerts";
		let day = match day {
			Some(day) => day,
			None => TransportTime::now().day()?,
		};
		let (year, month, date) = day.civil();
		let day = format!("{date:02}-{month:02}-{year:04}");
		let mut params = vec![
			("filterDateValid", day.as_str()),
			("filterPublicationStatus", "current"),
		];
		if let Some(stop) = stop {
			params.push(("itdLPxx_selStop", stop));
		}
		let found = self
			.read::<WireAlerts>(ACTION, "add_info", &params)
			.await?
			.infos
			.ok_or_else(|| {
				Self::error(
					ACTION,
					ApiFailureKind::Invalid,
					"the answer says neither what is wrong nor that nothing is",
				)
			})?;
		// where `infos` is told, nothing current in it is nothing wrong
		let mut alerts = found
			.current
			.into_iter()
			.flatten()
			.filter_map(TransportAlert::read)
			.collect::<Vec<_>>();
		alerts.sort_by_key(|alert| core::cmp::Reverse(alert.modified));
		// one told of twice is held once, as it was last changed
		let mut told = HashSet::new();
		alerts.retain(|alert| told.insert(alert.id.clone()));
		alerts.xok()
	}

	/// Those in force today of each stop watched, or of them all, each once.
	pub(crate) async fn watched_alerts(&self) -> Result<Vec<TransportAlert>> {
		if self.watched.is_empty() {
			return self.alerts(None, None).await;
		}
		let mut alerts = Vec::<TransportAlert>::new();
		for stop in &self.watched {
			for alert in self.alerts(Some(stop), None).await? {
				if !alerts.iter().any(|held| held.id == alert.id) {
					alerts.push(alert);
				}
			}
		}
		alerts.xok()
	}

	/// Each alert that comes, changes or is over.
	///
	/// They are compared rather than asked for by when they were modified,
	/// since trackwork told of weeks ahead comes to be in force on a day nobody
	/// modified it.
	pub(crate) fn changed_alerts(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		let mut stops = self.watched.clone();
		stops.sort();
		SnapshotFeed {
			product: Arc::new(self.clone()),
			resource: Self::ALERTS.into(),
			scope: FeedScope::Known(match stops.is_empty() {
				true => "all".into(),
				false => stops.join(",").into(),
			}),
			interval: Self::INTERVAL,
			look: move |_: Snapshot| -> Reply<Snapshot> {
				let this = this.clone();
				Box::pin(async move {
					// none is of a day, so each has the same and one that
					// goes is told of whenever it does
					let day = Date::from(Timestamp::UNIX_EPOCH);
					let mut now = Snapshot::new(day);
					for alert in this.watched_alerts().await? {
						now.hold(alert.id.clone(), day, &alert);
					}
					now.xok()
				})
			},
		}
	}
}
