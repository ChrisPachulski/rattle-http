//! Serves the routes of `app.rs` with rattle_http on rattle_rt. `server/tests/` talks to it, whether rustc or
//! Rattle compiled it. Prints the addresses of `app` and of `other_app`, which serves the files of
//! the folder that is the argument. Shuts down gracefully when its input ends.

mod port;
mod wait;

use std::io::Read;

use rattle_rt::net::TcpListener;
use rattle_rt::sync::watch;

async fn is_told(mut stop: watch::Receiver<bool>) {
    let _ = stop.wait_for(|is_set| *is_set).await;
}

fn main() {
    let runtime = rattle_rt::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("threads can be started");
    let files = std::env::args().nth(1).unwrap_or(String::from("."));
    let (tell, stop) = watch::channel(false);
    std::thread::spawn(move || {
        let mut input: Vec<u8> = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut input);
        let _ = tell.send(true);
    });
    runtime.block_on(async move {
        let one = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port is free");
        let two = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port is free");
        println!("{}", one.local_addr().expect("the listener is bound"));
        println!("{}", two.local_addr().expect("the listener is bound"));
        let other = port::other_app(std::path::Path::new(files.as_str()));
        let other_stop = is_told(stop.clone());
        let other = rattle_rt::spawn(async move {
            rattle_http::serve(two, other)
                .with_graceful_shutdown(other_stop)
                .await
        });
        let one = rattle_http::serve(one, port::app()).with_graceful_shutdown(is_told(stop));
        one.await.expect("serving doesn't fail");
        other
            .await
            .expect("the task ends")
            .expect("serving doesn't fail");
        println!("done");
    });
}
