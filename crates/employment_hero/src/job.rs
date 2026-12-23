//! The work Employment Hero does in the background: making shifts, showing
//! them to staff, hiding them again and removing them.
use crate::product::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl EmploymentHeroRoster {
	/// How many shifts one job takes.
	pub const JOB: usize = 30;

	/// Have `rest` done of `body`, answering once it is.
	///
	/// # Errors
	/// Errors where it failed, saying why, and with
	/// [`OutcomeUnknown`](ApiFailureKind::OutcomeUnknown) and where to `look`
	/// where that cannot be told.
	pub async fn job(
		&self,
		action: &'static str,
		rest: &str,
		body: &Json,
		look: &'static str,
	) -> Result<WireJob> {
		/// How long after each look to look again.
		const WAITS: [u64; 7] = [0, 1, 1, 2, 4, 8, 15];
		let request =
			Request::post(self.path(&format!("rostered_shifts/{rest}")).await?)
				.with_json_body(body)?;
		let mut job = self
			.api
			.send(action, request, Resend::Once { look })
			.await?
			.json::<WireData<WireJob>>()?
			.data;
		let id = job.id.clone();
		let unknown = |said: String| {
			Self::failure(
				action,
				ApiFailureKind::OutcomeUnknown,
				format!("Employment Hero took it, and {said}: {look}"),
			)
		};
		let mut waits = WAITS.into_iter();
		loop {
			match job.status.as_str() {
				"completed" => return job.xok(),
				"failed" => {
					return Err(Self::failure(
						action,
						ApiFailureKind::Invalid,
						match job.job_errors.is_empty() {
							true => "it failed, and says not why".into(),
							false => job.job_errors.join(", "),
						},
					));
				}
				_ => {}
			}
			let Some(wait) = waits.next() else {
				return Err(unknown("it is not done yet".into()));
			};
			Self::wait(Duration::from_secs(wait)).await;
			let path = format!(
				"rostered_shifts/job_status/{}",
				Self::job_path(&id).ok_or_else(|| {
					unknown("its job has no id to ask after".into())
				})?
			);
			job = self
				.read::<WireJob>("read a job's status", &path)
				.await
				.map_err(|err| unknown(err.to_string()))?;
		}
	}

	/// The id of a job as part of a path, ie `bulk_publish_<uuid>`.
	fn job_path(id: &str) -> Option<&str> {
		(!id.is_empty()
			&& id.chars().all(|char| {
				char.is_ascii_alphanumeric() || matches!(char, '-' | '_')
			}))
		.then_some(id)
	}

	/// As [`job`](Self::job), of the shifts `ids`, no more than
	/// [`JOB`](Self::JOB).
	pub async fn job_of(
		&self,
		action: &'static str,
		rest: &str,
		ids: &[ShiftId],
		look: &'static str,
	) -> Result<WireJob> {
		self.job(action, rest, &json!({ "ids": ids }), look).await
	}

	/// Sleep for `wait`, the future `Send` on every target: a js timer is
	/// polled only on the thread that made it.
	async fn wait(wait: Duration) {
		if wait.is_zero() {
			return;
		}
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(time_ext::sleep(wait)).await;
			} else {
				time_ext::sleep(wait).await;
			}
		}
	}
}
