use super::super::SourceVerification;
use super::{Output, StreamOutput, MAX_TURN, POLL_INTERVAL};
use process_wrap::std::{ChildWrapper, CommandWrap, CreationFlags, JobObject, KillOnDrop};
use std::any::Any;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
};
use std::thread::{self, Scope};
use std::time::Instant;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const READ_BYTES: usize = 8192;
const QUEUED_EVENTS: usize = 8;

enum PipeEvent {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    Error(&'static str),
}

pub(super) fn supervise(
    mut command: Command,
    prompt: &str,
    output: &mut Output,
    cancel: &AtomicBool,
    verified_asset: Option<SourceVerification>,
    publish: impl Fn(&Output),
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Stopped.".into());
    }
    let program = Path::new(command.get_program());
    if !program.is_absolute()
        || program
            .extension()
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("exe"))
    {
        return Err("The Agent requires an absolute path to a native Windows executable.".into());
    }

    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let provider = output.provider.label();

    thread::scope(|scope| {
        // Assignment happens while the provider is suspended. The last job
        // handle also kills the job on abnormal editor exit.
        let mut child = CommandWrap::from(command)
            .wrap(CreationFlags(CREATE_NO_WINDOW))
            .wrap(JobObject)
            .wrap(KillOnDrop)
            .spawn()
            .map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    format!("Install {provider} or add it to your PATH.")
                } else {
                    format!("Could not start {provider}. Check the CLI installation.")
                }
            })?;
        // Keep the verified files in place through process creation. The
        // provider can read or edit project assets during the turn.
        drop(verified_asset);
        let (sender, events) = mpsc::sync_channel(QUEUED_EVENTS);
        let mut streams = StreamOutput::default();

        let work = start_pipes(scope, &mut *child, prompt, sender).and_then(|()| {
            // KillOnDrop wraps JobObject, which wraps the native child. Poll
            // the leader without waiting for descendants that may hold its pipes.
            let leader = (child.inner_mut().inner_mut() as &mut dyn Any)
                .downcast_mut::<Child>()
                .ok_or("Could not check the Agent process state.")?;
            watch(leader, &events, &mut streams, output, cancel, &publish)
        });

        // All exits use the job, including partial pipe setup. Killing the job
        // releases blocked pipe operations before the scope joins the workers.
        let status = child
            .start_kill()
            .map_err(|_| "Could not stop the Agent process tree.")
            .and_then(|()| {
                child
                    .wait()
                    .map_err(|_| "Could not collect the Agent process result.")
            });
        drop(child);
        let status = status?;
        if cancel.load(Ordering::Acquire) {
            return Err("Stopped.".into());
        }
        work?;

        // Both OS pipes may still contain bytes the exited provider wrote.
        // The channel closes once every pipe worker has delivered its data.
        for event in events {
            if cancel.load(Ordering::Acquire) {
                return Err("Stopped.".into());
            }
            receive(event, &mut streams, output, &publish)?;
        }
        output.finish(status, &streams.diagnostic)
    })
}

fn start_pipes<'scope>(
    scope: &'scope Scope<'scope, '_>,
    child: &mut dyn ChildWrapper,
    prompt: &'scope str,
    sender: SyncSender<PipeEvent>,
) -> Result<(), String> {
    let error = "Could not open the Agent input and output streams.";
    let mut input = child.stdin().take().ok_or(error)?;
    let stdout = child.stdout().take().ok_or(error)?;
    let stderr = child.stderr().take().ok_or(error)?;
    start_reader(scope, stdout, sender.clone(), PipeEvent::Stdout).map_err(|_| error)?;
    start_reader(scope, stderr, sender.clone(), PipeEvent::Stderr).map_err(|_| error)?;
    thread::Builder::new()
        .name("rot-agent-input".into())
        .spawn_scoped(scope, move || {
            if let Err(error) = input.write_all(prompt.as_bytes()) {
                // An early exit can still provide a useful stderr diagnostic.
                if error.kind() != io::ErrorKind::BrokenPipe {
                    let _ =
                        sender.send(PipeEvent::Error("Could not send the prompt to the Agent."));
                }
            }
        })
        .map_err(|_| error)?;
    Ok(())
}

fn start_reader<'scope>(
    scope: &'scope Scope<'scope, '_>,
    mut pipe: impl Read + Send + 'scope,
    sender: SyncSender<PipeEvent>,
    event: fn(Vec<u8>) -> PipeEvent,
) -> io::Result<()> {
    thread::Builder::new()
        .name("rot-agent-output".into())
        .spawn_scoped(scope, move || {
            let mut buffer = [0; READ_BYTES];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(size) => {
                        if sender.send(event(buffer[..size].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) if error.kind() == io::ErrorKind::BrokenPipe => break,
                    Err(_) => {
                        let _ = sender.send(PipeEvent::Error("Could not read the Agent response."));
                        break;
                    }
                }
            }
        })
        .map(|_| ())
}

fn watch(
    leader: &mut Child,
    events: &Receiver<PipeEvent>,
    streams: &mut StreamOutput,
    output: &mut Output,
    cancel: &AtomicBool,
    publish: &impl Fn(&Output),
) -> Result<(), String> {
    let start = Instant::now();
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Stopped.".into());
        }
        if start.elapsed() >= MAX_TURN {
            return Err("The Agent turn took too long. Try a shorter prompt.".into());
        }
        if leader
            .try_wait()
            .map_err(|_| "Could not check the Agent process state.")?
            .is_some()
        {
            return Ok(());
        }
        match events.recv_timeout(POLL_INTERVAL) {
            Ok(event) => receive(event, streams, output, publish)?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(POLL_INTERVAL),
        }
    }
}

fn receive(
    event: PipeEvent,
    streams: &mut StreamOutput,
    output: &mut Output,
    publish: &impl Fn(&Output),
) -> Result<(), String> {
    match event {
        PipeEvent::Stdout(bytes) => streams.stdout(&bytes, output)?,
        PipeEvent::Stderr(bytes) => streams.stderr(&bytes)?,
        PipeEvent::Error(error) => return Err(error.into()),
    }
    if output.changed {
        publish(output);
        output.changed = false;
    }
    Ok(())
}
