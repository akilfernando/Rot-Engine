//! A program and everything it starts, stopped together. Stopping only the
//! program would leave a script it started running, holding its pipes open.
use std::io;
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus};
use std::time::Duration;

/// How long a program and all it started may take to end by themselves.
#[derive(Clone, Copy)]
pub(crate) struct Grace {
    /// After an interrupt, as Ctrl+C sends it. Programs that put files aside
    /// while they work put them back on it.
    pub interrupt: Duration,
    /// After the request to end that follows.
    pub terminate: Duration,
}

pub(crate) struct ProcessGroup(imp::Group);

pub(crate) type Pipes = (Option<ChildStdin>, Option<ChildStdout>, Option<ChildStderr>);

impl ProcessGroup {
    pub fn spawn(command: Command) -> io::Result<Self> {
        imp::Group::spawn(command).map(Self)
    }

    pub fn pipes(&mut self) -> Pipes {
        self.0.pipes()
    }

    /// Whether the program itself has ended. What it started may go on.
    pub fn ended(&mut self) -> io::Result<bool> {
        self.0.ended()
    }

    /// The result of a program that has ended.
    pub fn result(mut self) -> io::Result<ExitStatus> {
        self.0.wait()
    }

    /// Asks the program and all it started to end, twice, and then ends what
    /// still runs. Whether they all ended by themselves; on Windows, which
    /// has no such request, they never do.
    pub fn stop(mut self, grace: Grace) -> bool {
        let willing = self.0.ask_to_end(grace);
        self.0.end_all();
        let _ = self.0.wait();
        willing
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Grace, Pipes};
    use rustix::process::{kill_process_group, waitid, Pid, Signal, WaitId, WaitidOptions};
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, ExitStatus};
    use std::time::{Duration, Instant};

    pub(super) struct Group {
        child: Child,
        id: Pid,
    }

    impl Group {
        pub fn spawn(mut command: Command) -> io::Result<Self> {
            let child = command.process_group(0).spawn()?;
            let id = Pid::from_raw(child.id() as i32).expect("a process number is positive");
            Ok(Self { child, id })
        }

        pub fn pipes(&mut self) -> Pipes {
            (
                self.child.stdin.take(),
                self.child.stdout.take(),
                self.child.stderr.take(),
            )
        }

        /// Leaves the ended program to be collected by `wait`, so its number
        /// stays its own while the group is signalled.
        pub fn ended(&mut self) -> io::Result<bool> {
            let options = WaitidOptions::NOHANG | WaitidOptions::EXITED | WaitidOptions::NOWAIT;
            match waitid(WaitId::Pid(self.id), options) {
                Ok(ended) => Ok(ended.is_some()),
                Err(rustix::io::Errno::INTR) => Ok(false),
                Err(error) => Err(error.into()),
            }
        }

        /// The program is not collected before `wait`, so the number of the
        /// group cannot pass to another one between these signals.
        pub fn ask_to_end(&mut self, grace: Grace) -> bool {
            for (signal, grace) in [
                (Signal::Int, grace.interrupt),
                (Signal::Term, grace.terminate),
            ] {
                let _ = kill_process_group(self.id, signal);
                let asked = Instant::now();
                loop {
                    if self.all_ended() {
                        return true;
                    }
                    if asked.elapsed() >= grace {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            false
        }

        /// Whether nothing of the group runs any more. One look can miss a
        /// program that was started during it; a second one finds it.
        fn all_ended(&mut self) -> bool {
            self.ended().unwrap_or(true) && !(0..2).any(|_| runs(self.id))
        }

        pub fn end_all(&mut self) {
            let _ = kill_process_group(self.id, Signal::Kill);
        }

        pub fn wait(&mut self) -> io::Result<ExitStatus> {
            self.child.wait()
        }
    }

    /// Whether a program of this group runs. The kernel counts one that ended
    /// and was not collected as a member, so each is looked at.
    #[cfg(target_os = "linux")]
    fn runs(group: Pid) -> bool {
        let group = group.as_raw_nonzero().to_string();
        let Ok(processes) = std::fs::read_dir("/proc") else {
            return true;
        };
        processes.flatten().any(|process| {
            let number = process.file_name();
            if !number.as_encoded_bytes()[0].is_ascii_digit() {
                return false;
            }
            // "12 (a name) S 1 34 …": the state, the parent and the group.
            let stat = std::fs::read(process.path().join("stat")).unwrap_or_default();
            let stat = String::from_utf8_lossy(&stat);
            let mut fields = stat
                .rsplit_once(") ")
                .map_or("", |(_, fields)| fields)
                .split(' ');
            let state = fields.next();
            !matches!(state, Some("Z" | "X")) && fields.nth(1) == Some(&group)
        })
    }

    /// Other systems leave out the ones that ended when they signal a group.
    #[cfg(not(target_os = "linux"))]
    fn runs(group: Pid) -> bool {
        rustix::process::test_kill_process_group(group).is_ok()
    }
}

#[cfg(windows)]
mod imp {
    use super::{Grace, Pipes};
    use process_wrap::std::{ChildWrapper, CommandWrap, CreationFlags, JobObject, KillOnDrop};
    use std::any::Any;
    use std::io;
    use std::process::{Child, Command, ExitStatus};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub(super) struct Group(Box<dyn ChildWrapper>);

    impl Group {
        pub fn spawn(command: Command) -> io::Result<Self> {
            CommandWrap::from(command)
                .wrap(CreationFlags(CREATE_NO_WINDOW))
                .wrap(JobObject)
                .wrap(KillOnDrop)
                .spawn()
                .map(Self)
        }

        pub fn pipes(&mut self) -> Pipes {
            (
                self.0.stdin().take(),
                self.0.stdout().take(),
                self.0.stderr().take(),
            )
        }

        /// The program alone: the job goes on while what it started runs.
        pub fn ended(&mut self) -> io::Result<bool> {
            let leader = (self.0.inner_mut().inner_mut() as &mut dyn Any)
                .downcast_mut::<Child>()
                .ok_or_else(|| io::Error::other("The process state is not available."))?;
            Ok(leader.try_wait()?.is_some())
        }

        pub fn ask_to_end(&mut self, _: Grace) -> bool {
            false
        }

        pub fn end_all(&mut self) {
            let _ = self.0.start_kill();
        }

        pub fn wait(&mut self) -> io::Result<ExitStatus> {
            // Waiting for the job would wait for all it started.
            if let Some(leader) =
                (self.0.inner_mut().inner_mut() as &mut dyn Any).downcast_mut::<Child>()
            {
                return leader.wait();
            }
            self.0.wait()
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Starts a program that starts another one and ends when it is asked to.
    /// The other one runs `script`.
    fn stop(script: &str, grace: Duration) -> (bool, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let mut command = Command::new("sh");
        let script = format!("{script}\ntouch started\nwhile :; do sleep 0.05; done");
        command
            .args(["-c", "sh -c \"$0\" & while :; do sleep 0.05; done", &script])
            .current_dir(folder.path());
        let group = ProcessGroup::spawn(command).unwrap();
        while !folder.path().join("started").exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let grace = Grace {
            interrupt: Duration::from_millis(50),
            terminate: grace,
        };
        (group.stop(grace), folder)
    }

    #[test]
    fn all_a_program_started_gets_the_time_to_end() {
        let long = Duration::from_secs(120);
        let (willing, folder) = stop("trap 'sleep 0.5; touch tidied; exit' TERM", long);
        assert!(willing && folder.path().join("tidied").exists());
        assert!(!stop("trap '' INT TERM", Duration::from_millis(50)).0);
    }
}
