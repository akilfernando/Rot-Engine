//! A program and everything it starts, stopped together. Stopping only the
//! program would leave a script it started running, holding its pipes open.
use std::io;
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus};
use std::time::{Duration, Instant};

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

    /// Ask the program and all it started to end, wait up to `grace` for
    /// that, and then end them. Windows has no such request: they end now.
    pub fn stop(mut self, grace: Duration) {
        if self.0.ask_to_end() {
            let asked = Instant::now();
            while asked.elapsed() < grace && !self.0.ended().unwrap_or(true) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.0.end_all();
        let _ = self.0.wait();
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Pipes;
    use rustix::process::{kill_process_group, waitid, Pid, Signal, WaitId, WaitidOptions};
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, ExitStatus};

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

        pub fn ask_to_end(&mut self) -> bool {
            kill_process_group(self.id, Signal::Term).is_ok()
        }

        pub fn end_all(&mut self) {
            let _ = kill_process_group(self.id, Signal::Kill);
        }

        pub fn wait(&mut self) -> io::Result<ExitStatus> {
            self.child.wait()
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::Pipes;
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

        pub fn ask_to_end(&mut self) -> bool {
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
