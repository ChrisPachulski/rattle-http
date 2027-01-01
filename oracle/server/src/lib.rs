//! Starts and stops the program of this package, for its tests.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

/// The running program. It is killed when this is dropped.
pub struct Program {
    pub child: Child,
    /// What it prints after the addresses.
    pub output: BufReader<ChildStdout>,
    /// Where `app` and `other_app` are.
    pub addresses: [SocketAddr; 2],
}

impl Program {
    pub fn start(path: &OsStr, files: &Path) -> Program {
        let mut child = Command::new(path)
            .arg(files)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut address = || {
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            line.trim_end().parse::<SocketAddr>().unwrap()
        };
        let addresses = [address(), address()];
        Program {
            child,
            output,
            addresses,
        }
    }

    /// Ends its input, which is the signal to shut down.
    pub fn tell_to_stop(&mut self) {
        drop(self.child.stdin.take());
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
