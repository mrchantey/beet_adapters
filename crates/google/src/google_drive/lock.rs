//! [`DriveLock`], which keeps the writers of this adapter off a folder.
use super::api::*;
use super::types::*;
use async_lock::Mutex;
use async_lock::MutexGuardArc;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;

/// Drive writes over whatever a file has become, but creates one file under one
/// id, so a file created is a claim only one can win.
///
/// A folder that was ever locked holds a marker, naming the id of a link. Who
/// creates that link holds the folder until it says so or the link lapses, and
/// the link names the id of the next. Each is an empty file, what it says in its
/// properties, and none is shown by the adapter.
///
/// It keeps no person and no other app from the folder.
#[derive(Clone)]
pub(super) struct DriveLock {
	api: DriveApi,
	/// By marker, the folders a caller holds.
	held: Arc<Mutex<HashMap<SmolStr, DriveLink>>>,
	/// By marker, for one write at a time among those of this process.
	writing: Arc<Mutex<HashMap<SmolStr, Arc<Mutex<()>>>>>,
}

/// A link created, and so a folder held.
#[derive(Clone)]
struct DriveLink {
	marker: SmolStr,
	id: SmolStr,
	next: SmolStr,
	/// Those before it, which nobody released.
	lapsed: Vec<SmolStr>,
	/// By the local clock, and no later than by Drive's.
	until: Timestamp,
}

/// A folder kept for one write.
pub(super) struct DriveHold {
	/// None where a caller holds the folder, and goes on doing so.
	link: Option<DriveLink>,
	_writing: MutexGuardArc<()>,
}

impl DriveLock {
	const MARKER: &'static str = ".beet-lock";
	const LINK: &'static str = ".beet-lock-link";
	const ABOUT: &'static str =
		"Keeps two apps from writing here at once. Safe to remove.";
	/// How long a caller holds a folder, and what any write is given over the
	/// time its bytes take.
	const LASTS: Duration = Duration::from_secs(120);
	/// The slowest upload allowed for, in bytes a second.
	const SLOWEST: u64 = 128 * 1024;
	/// How long another is waited for.
	const PATIENCE: Duration = Duration::from_secs(10 * 60);
	/// How often another is asked after.
	const EVERY: Duration = Duration::from_secs(1);

	pub fn new(api: DriveApi) -> Self {
		Self {
			api,
			held: default(),
			writing: default(),
		}
	}

	/// Whether a file is one of the lock's own.
	pub fn is_name(name: &str) -> bool {
		name == Self::MARKER || name == Self::LINK
	}

	/// How long to hold a folder for a write of this many bytes.
	pub fn lasts(bytes: usize) -> Duration {
		Self::LASTS + Duration::from_secs(bytes as u64 / Self::SLOWEST)
	}

	/// The future `Send` on every target: a js timer is polled only on the
	/// thread that made it.
	async fn wait() {
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(time_ext::sleep(Self::EVERY))
					.await;
			} else {
				time_ext::sleep(Self::EVERY).await;
			}
		}
	}

	/// Hold `folder` for a caller.
	pub async fn lock(&self, folder: &str) -> Result<FolderLock> {
		let marker = self.marker(folder).await?;
		let link = self.take(folder, marker, Self::LASTS).await?;
		let until = link.until;
		self.held
			.lock()
			.await
			.insert(link.marker.clone(), link.clone());
		let this = self.clone();
		FolderLock::new(until, move || {
			Box::pin(async move {
				// held again since it lapsed, that one is another's to give up
				let mut held = this.held.lock().await;
				if held.get(&link.marker).is_some_and(|now| now.id == link.id) {
					held.remove(&link.marker);
				}
				drop(held);
				this.free(&link).await
			})
		})
		.xok()
	}

	/// Hold `folder` for one write of `lasts`. None where nobody ever locked it,
	/// unless `is_guarded`, and where this account may not add to it.
	pub async fn hold(
		&self,
		folder: &str,
		is_guarded: bool,
		lasts: Duration,
	) -> Result<Option<DriveHold>> {
		// 1. what to hold it by
		let marker = match self.find_marker(folder).await? {
			Some(marker) => marker,
			None if !is_guarded => return None.xok(),
			None => match self.marker(folder).await {
				Err(err) if DriveApi::is(&err, ApiFailureKind::Forbidden) => {
					return None.xok();
				}
				marker => marker?,
			},
		};
		// 2. before any other write here
		let writing = self
			.writing
			.lock()
			.await
			.entry(marker.id.clone())
			.or_default()
			.clone();
		let writing = writing.lock_arc().await;
		// 3. as whoever holds it here, for as long as this takes
		let held = self.held.lock().await.get(&marker.id).cloned();
		if let Some(link) = held
			&& link.until > Timestamp::now()
		{
			self.extend(link, lasts).await?;
			return Some(DriveHold {
				link: None,
				_writing: writing,
			})
			.xok();
		}
		// 4. else by a link of its own
		match self.take(folder, marker, lasts).await {
			Err(err) if DriveApi::is(&err, ApiFailureKind::Forbidden) => {
				None.xok()
			}
			link => Some(DriveHold {
				link: Some(link?),
				_writing: writing,
			})
			.xok(),
		}
	}

	/// Give up what was held for a write. The write is made whether or not this
	/// works, and the link lapses if it does not.
	pub async fn give_up(&self, hold: Option<DriveHold>) {
		if let Some(DriveHold {
			link: Some(link), ..
		}) = hold && let Err(err) = self.free(&link).await
		{
			warn!(
				"a folder of google drive may stay held until it lapses: {err}"
			);
		}
	}

	/// The marker of a folder, the oldest where two were made at once.
	async fn find_marker(&self, folder: &str) -> Result<Option<DriveFile>> {
		self.api
			.named(folder, Self::MARKER)
			.await?
			.into_iter()
			.find(|marker| marker.properties.contains_key("next"))
			.xok()
	}

	async fn marker(&self, folder: &str) -> Result<DriveFile> {
		if let Some(marker) = self.find_marker(folder).await? {
			return marker.xok();
		}
		let [id, next] = self.api.reserve::<2>().await?;
		let about = Self::file(folder, Self::MARKER, json!({ "next": next }));
		let made = self.api.create(&id, about, None).await?.file;
		// another may have made one meanwhile
		self.find_marker(folder).await?.unwrap_or(made).xok()
	}

	fn file(
		folder: &str,
		name: &str,
		properties: serde_json::Value,
	) -> serde_json::Value {
		json!({
			"name": name,
			"parents": [folder],
			"mimeType": "text/plain",
			"description": Self::ABOUT,
			"properties": properties,
		})
	}

	/// Follow the links from the marker's to the first that can be created.
	async fn take(
		&self,
		folder: &str,
		marker: DriveFile,
		lasts: Duration,
	) -> Result<DriveLink> {
		let patience = Timestamp::now() + Self::PATIENCE;
		let by = CallToken::mint();
		let mut lapsed = Vec::new();
		let mut id = Self::next(&marker)?;
		loop {
			let [next] = self.api.reserve::<1>().await?;
			// Drive's clock starts no sooner than this
			let asked = Timestamp::now();
			let about = Self::file(
				folder,
				Self::LINK,
				json!({
					"next": next,
					"by": by.as_str(),
					"seconds": lasts.as_secs().to_string(),
				}),
			);
			let created = match self.api.create(&id, about, None).await {
				Ok(created) => created,
				// it may be there all the same, and nobody would give it up
				Err(err) => match self.api.look(&id).await {
					Ok((file, now)) if Self::is_by(&file, &by) => CreatedFile {
						file,
						is_new: false,
						now,
					},
					_ => return Err(err),
				},
			};
			if created.is_new || Self::is_by(&created.file, &by) {
				return DriveLink {
					marker: marker.id,
					next: Self::next(&created.file)?,
					id,
					lapsed,
					until: asked + lasts,
				}
				.xok();
			}
			// another's, passed by once it is over
			let (mut link, mut now) = (created.file, created.now);
			while !Self::is_over(&link, now) {
				if Timestamp::now() > patience {
					bevybail!(
						"the folder `{folder}` is held by another and was not \
						 given up"
					);
				}
				Self::wait().await;
				(link, now) = self.api.look(&id).await?;
			}
			lapsed.push(core::mem::replace(&mut id, Self::next(&link)?));
		}
	}

	/// Have a link last at least `lasts` from now.
	async fn extend(&self, mut link: DriveLink, lasts: Duration) -> Result {
		let until = Timestamp::now() + lasts;
		if until <= link.until {
			return OK;
		}
		let more = Duration::from_millis(
			(until.millis() - link.until.millis()) as u64,
		) + Duration::from_secs(1);
		let (file, _) = self.api.look(&link.id).await?;
		let seconds = Self::seconds(&file) + more.as_secs();
		let about = json!({ "properties": { "seconds": seconds.to_string() } });
		self.api
			.patch("extend lock", &link.id, &about, None)
			.await?;
		link.until = until;
		self.held.lock().await.insert(link.marker.clone(), link);
		OK
	}

	/// Say a link is over, and only then have the marker pass it by and put it
	/// in the trash, so that whoever reads the marker meanwhile still finds it.
	async fn free(&self, link: &DriveLink) -> Result {
		let over = json!({ "properties": { "over": "true" } });
		self.api
			.patch("give up lock", &link.id, &over, None)
			.await?;
		let next = json!({ "properties": { "next": link.next } });
		self.api
			.patch("give up lock", &link.marker, &next, None)
			.await?;
		for id in link.lapsed.iter().chain([&link.id]) {
			let trashed = json!({ "trashed": true });
			match self.api.patch("give up lock", id, &trashed, None).await {
				// only its owner may, and the folder is given up all the same
				Err(err) if DriveApi::is(&err, ApiFailureKind::Forbidden) => {}
				patched => {
					patched?;
				}
			}
		}
		OK
	}

	fn next(file: &DriveFile) -> Result<SmolStr> {
		file.properties.get("next").cloned().ok_or_else(|| {
			bevyhow!(
				"the file `{}`, a lock of beet's, was changed by another: put \
				 it in the trash",
				file.id
			)
		})
	}

	/// Whether the link is one this very call created.
	fn is_by(link: &DriveFile, by: &CallToken) -> bool {
		link.properties
			.get("by")
			.is_some_and(|found| found == by.as_str())
	}

	fn seconds(link: &DriveFile) -> u64 {
		link.properties
			.get("seconds")
			.and_then(|seconds| seconds.parse::<u64>().ok())
			.unwrap_or_default()
	}

	/// Whether nobody holds a folder by `link` any more, at Drive's `now`.
	fn is_over(link: &DriveFile, now: Option<Timestamp>) -> bool {
		let lapses = link
			.created()
			.map(|created| created + Duration::from_secs(Self::seconds(link)));
		link.properties.contains_key("over")
			|| lapses.is_none_or(|lapses| {
				lapses < now.unwrap_or_else(Timestamp::now)
			})
	}
}
