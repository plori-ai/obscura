use std::path::Path;
use std::process::Child;
use std::time::Duration;

pub const HANG_TIMEOUT: Duration = Duration::from_secs(120);

pub async fn read<T: serde::de::DeserializeOwned>(child: &mut Child, path: &Path) -> T {
    tokio::time::timeout(HANG_TIMEOUT, async {
        loop {
            match std::fs::read(path) {
                Ok(bytes) => return serde_json::from_slice(&bytes).expect("ready JSON"),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("cannot read {}: {error}", path.display()),
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("server exited before publishing readiness: {status}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("server did not publish {}", path.display()))
}
