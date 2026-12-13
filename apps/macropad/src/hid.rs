//! Writing reports to the computer from a thread of its own, so the loop
//! that reads the ring never waits on USB (DESIGN.md, "Writing to the
//! computer").

use crate::keys::Step;
use crate::report;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What reports go to: `/dev/hidg0` on a unit, a fake in tests.
pub trait Port: Send + 'static {
    /// One whole report; `WouldBlock` when the last one has not gone yet.
    fn write(&mut self, report: &[u8]) -> io::Result<()>;
}

/// What the app asks to send.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Each pressed and released in turn, with PAUSE between them.
    Steps(Vec<Step>),
    /// One report as it is (the wheel's).
    Report(Vec<u8>),
    /// Nothing pressed, on each report.
    Release,
}

/// How long a report may wait to go before the queue is dropped.
pub const GIVE_UP: Duration = Duration::from_millis(100);
/// Between one press's release and the next press.
pub const PAUSE: Duration = Duration::from_millis(10);

pub struct Hid {
    tx: Option<Sender<Job>>,
    dropped: Arc<AtomicBool>,
    done: Receiver<()>,
}

impl Hid {
    pub fn spawn(port: impl Port) -> Hid {
        let (tx, rx) = channel();
        let (done_tx, done) = channel();
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = dropped.clone();
        std::thread::spawn(move || {
            Writer { port, dropped: flag, owe_release: false }.run(rx);
            let _ = done_tx.send(());
        });
        Hid { tx: Some(tx), dropped, done }
    }

    pub fn send(&self, job: Job) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(job);
        }
    }

    /// Whether reports were dropped since the last call.
    pub fn take_dropped(&self) -> bool {
        self.dropped.swap(false, Ordering::SeqCst)
    }

    /// Sends a release of everything, after what is queued, and waits up to
    /// `wait` for the queue to empty: on leaving.
    pub fn finish(mut self, wait: Duration) {
        self.send(Job::Release);
        self.tx = None;
        let _ = self.done.recv_timeout(wait);
    }
}

struct Writer<P: Port> {
    port: P,
    dropped: Arc<AtomicBool>,
    /// Reports were dropped, maybe a press without its release: a release
    /// of everything goes first once anything can go again.
    owe_release: bool,
}

impl<P: Port> Writer<P> {
    fn run(&mut self, rx: Receiver<Job>) {
        while let Ok(job) = rx.recv() {
            if self.owe_release && !matches!(job, Job::Release) && self.release().is_err() {
                self.drop_queue(&rx);
                continue;
            }
            if self.job(&job).is_err() {
                self.drop_queue(&rx);
            }
        }
    }

    fn job(&mut self, job: &Job) -> io::Result<()> {
        match job {
            Job::Steps(steps) => {
                for (i, step) in steps.iter().enumerate() {
                    if i > 0 {
                        std::thread::sleep(PAUSE);
                    }
                    let (press, release) = match *step {
                        Step::Key { modifiers, key } => (report::keyboard(modifiers, key), report::keyboard(0, 0)),
                        Step::Media(usage) => (report::consumer(usage), report::consumer(0)),
                    };
                    self.write(&press)?;
                    self.write(&release)?;
                }
                Ok(())
            }
            Job::Report(r) => self.write(r),
            Job::Release => self.release(),
        }
    }

    fn release(&mut self) -> io::Result<()> {
        for r in report::release_all() {
            self.write(&r)?;
        }
        self.owe_release = false;
        Ok(())
    }

    fn write(&mut self, report: &[u8]) -> io::Result<()> {
        let start = Instant::now();
        loop {
            match self.port.write(report) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && start.elapsed() < GIVE_UP => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                other => return other,
            }
        }
    }

    fn drop_queue(&mut self, rx: &Receiver<Job>) {
        let n = rx.try_iter().count();
        self.owe_release = true;
        self.dropped.store(true, Ordering::SeqCst);
        eprintln!("macropad: the computer is not taking reports; dropped {} waiting", n + 1);
    }
}

/// `/dev/hidg0`, opened when first written (it is there only once the
/// gadget is up), and opened again after an error.
#[cfg(target_os = "linux")]
pub struct Device {
    path: std::path::PathBuf,
    file: Option<std::fs::File>,
}

#[cfg(target_os = "linux")]
impl Device {
    pub fn new(path: impl Into<std::path::PathBuf>) -> Device {
        Device { path: path.into(), file: None }
    }
}

#[cfg(target_os = "linux")]
impl Port for Device {
    fn write(&mut self, report: &[u8]) -> io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if self.file.is_none() {
            let f = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&self.path)?;
            self.file = Some(f);
        }
        let f = self.file.as_mut().expect("opened above");
        match f.write(report) {
            Ok(n) if n == report.len() => Ok(()),
            Ok(n) => Err(io::Error::other(format!("wrote {n} of {} bytes", report.len()))),
            Err(e) => {
                if e.kind() != io::ErrorKind::WouldBlock {
                    self.file = None;
                }
                Err(e)
            }
        }
    }
}

/// Prints each report, for the simulator.
pub struct Print;

impl Port for Print {
    fn write(&mut self, report: &[u8]) -> io::Result<()> {
        let hex: Vec<String> = report.iter().map(|b| format!("{b:02x}")).collect();
        println!("hid: {}", hex.join(" "));
        Ok(())
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    /// Keeps what was written; refuses every write while `blocked`.
    #[derive(Clone, Default)]
    pub struct Fake {
        pub sent: Arc<Mutex<Vec<Vec<u8>>>>,
        pub blocked: Arc<AtomicBool>,
    }

    impl Port for Fake {
        fn write(&mut self, report: &[u8]) -> io::Result<()> {
            if self.blocked.load(Ordering::SeqCst) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            self.sent.lock().unwrap().push(report.to_vec());
            Ok(())
        }
    }

    impl Fake {
        pub fn take(&self) -> Vec<Vec<u8>> {
            std::mem::take(&mut self.sent.lock().unwrap())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;
    use crate::keys::{LEFT_CTRL, VOLUME_UP};

    fn settle() {
        std::thread::sleep(Duration::from_millis(60));
    }

    #[test]
    fn a_press_is_the_press_then_the_release() {
        let port = Fake::default();
        let hid = Hid::spawn(port.clone());
        hid.send(Job::Steps(vec![Step::Key { modifiers: LEFT_CTRL, key: 0x06 }, VOLUME_UP]));
        hid.finish(Duration::from_secs(1));
        let sent = port.take();
        assert_eq!(
            sent[..4],
            [report::keyboard(LEFT_CTRL, 0x06), report::keyboard(0, 0), report::consumer(0xe9), report::consumer(0)]
        );
        // finish() releases everything after what was queued.
        assert_eq!(sent[4..], report::release_all());
    }

    #[test]
    fn a_computer_not_reading_drops_the_queue_then_releases_first() {
        let port = Fake::default();
        port.blocked.store(true, Ordering::SeqCst);
        let hid = Hid::spawn(port.clone());
        let a = Job::Steps(vec![Step::Key { modifiers: 0, key: 0x04 }]);
        for _ in 0..5 {
            hid.send(a.clone());
        }
        std::thread::sleep(GIVE_UP * 3);
        assert!(hid.take_dropped());
        assert!(!hid.take_dropped(), "told once");
        assert!(port.take().is_empty());
        port.blocked.store(false, Ordering::SeqCst);
        hid.send(a);
        settle();
        let sent = port.take();
        assert_eq!(sent[..3], report::release_all());
        assert_eq!(sent[3..], [report::keyboard(0, 0x04), report::keyboard(0, 0)]);
        hid.finish(Duration::from_secs(1));
    }

    #[test]
    fn finish_does_not_wait_for_ever() {
        let port = Fake::default();
        port.blocked.store(true, Ordering::SeqCst);
        let hid = Hid::spawn(port);
        let start = Instant::now();
        hid.finish(Duration::from_millis(500));
        assert!(start.elapsed() < Duration::from_millis(450), "gave up after {:?}", start.elapsed());
    }
}
