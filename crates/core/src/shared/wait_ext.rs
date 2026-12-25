//! Waiting out what a vendor asks to be waited.
use beet::prelude::*;

/// Sleep for `wait`, the future `Send` on every target: a js timer is polled
/// only on the thread that made it.
pub async fn sleep(wait: Duration) {
	cfg_if! {
		if #[cfg(target_arch = "wasm32")] {
			beet::exports::SendWrapper::new(time_ext::sleep(wait)).await;
		} else {
			time_ext::sleep(wait).await;
		}
	}
}
