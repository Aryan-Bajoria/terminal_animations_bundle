//! CPU-time stopwatch for the frame-budget tests.

use std::time::Duration;

/// Measures CPU time spent by the calling thread, for asserting how much work a frame does.
///
/// Wall-clock time also counts the time the OS spends running something else, so on a busy
/// machine (a shared CI runner, tests running in parallel) a 0.2 ms frame can appear to take
/// over 10 ms. Start and read the timer on the same thread. Falls back to wall-clock time
/// where no per-thread CPU clock is available.
#[derive(Clone, Copy, Debug)]
pub struct CpuTimer {
    #[cfg(unix)]
    start: Duration,
    #[cfg(not(unix))]
    start: std::time::Instant,
}

impl CpuTimer {
    pub fn start() -> Self {
        Self {
            #[cfg(unix)]
            start: thread_cpu_time(),
            #[cfg(not(unix))]
            start: std::time::Instant::now(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        #[cfg(unix)]
        return thread_cpu_time().saturating_sub(self.start);
        #[cfg(not(unix))]
        return self.start.elapsed();
    }
}

#[cfg(unix)]
fn thread_cpu_time() -> Duration {
    // SAFETY: `ts` is a valid, writable timespec, and an all-zero timespec is a valid value.
    let (rc, ts) = unsafe {
        let mut ts: libc::timespec = std::mem::zeroed();
        let rc = libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts);
        (rc, ts)
    };
    // A zero reading would make every budget assertion pass, so fail loudly instead.
    assert_eq!(rc, 0, "CLOCK_THREAD_CPUTIME_ID is unavailable");
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn counts_work_but_not_waiting() {
        let timer = CpuTimer::start();
        std::thread::sleep(Duration::from_millis(60));
        if cfg!(unix) {
            assert!(timer.elapsed() < Duration::from_millis(30));
        }

        // Spin until 5 ms of CPU time has registered; a stuck clock trips the deadline.
        let timer = CpuTimer::start();
        let deadline = Instant::now() + Duration::from_secs(30);
        while timer.elapsed() < Duration::from_millis(5) {
            assert!(Instant::now() < deadline, "CPU clock is not advancing");
            std::hint::spin_loop();
        }
    }
}
