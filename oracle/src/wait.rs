/// Lets a handler take its time.
pub async fn wait(milliseconds: u64) {
    rattle_rt::time::sleep(std::time::Duration::from_millis(milliseconds)).await;
}
