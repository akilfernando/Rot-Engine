//! Transport workers own one stream each. Only the editor dispatches requests.
use super::*;

pub(super) fn spawn(
    mut stream: connection::Stream,
    authority: Authority,
    binding: Value,
    sender: mpsc::SyncSender<Pending>,
    ctx: egui::Context,
    peers: &Peers,
) -> std::io::Result<()> {
    let id = connection::unpredictable()?;
    let capability = connection::unpredictable()?;
    let (registered, ready) = mpsc::sync_channel(1);
    let peer = authority.clone();
    let worker = std::thread::Builder::new()
        .name("rot-mcp-peer".into())
        .spawn(move || {
            if ready.recv().is_err() {
                return;
            }
            let _ = serve(&mut stream, &peer, &binding, id, &capability, &sender, &ctx);
            peer.revoke();
            ctx.request_repaint();
        })?;
    peers.lock().unwrap().push(PeerEntry { authority, worker });
    let _ = registered.send(());
    Ok(())
}

pub(super) fn reap(peers: &Peers, all: bool) {
    // Snapshot activity outside the registry lock. The listener alone adds or
    // removes entries, so indices remain stable until it takes this lock again.
    let candidates: Vec<_> = peers
        .lock()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, peer)| all || peer.worker.is_finished())
        .map(|(index, peer)| (index, peer.authority.clone()))
        .collect();
    let retired: Vec<_> = candidates
        .into_iter()
        .filter(|(_, peer)| all || !peer.draining())
        .map(|(index, _)| index)
        .collect();
    if retired.is_empty() {
        return;
    }
    let workers: Vec<_> = {
        let mut peers = peers.lock().unwrap();
        retired
            .into_iter()
            .rev()
            .map(|index| peers.remove(index).worker)
            .collect()
    };
    for worker in workers {
        let _ = worker.join();
    }
}

fn serve(
    stream: &mut connection::Stream,
    authority: &Authority,
    binding: &Value,
    id: String,
    capability: &str,
    sender: &mpsc::SyncSender<Pending>,
    ctx: &egui::Context,
) -> std::io::Result<()> {
    let pid = connection::peer_pid(stream)?;
    let mut framing = connection::Framing::default();
    let hello_deadline = Instant::now() + connection::DEADLINE;
    let hello = loop {
        if !authority.active() || Instant::now() >= hello_deadline {
            return Ok(());
        }
        if let Some(value) = framing.poll(stream)? {
            break value;
        }
    };
    let client = hello.get("client").and_then(client_identity);
    let Some(bind_nonce) = hello["hello"].as_str().filter(|nonce| nonce.len() == 64) else {
        return connection::send(stream, &denied("wire_incompatible"));
    };
    if hello["wire"] != connection::WIRE
        || hello["binding"] != *binding
        || hello
            .as_object()
            .is_none_or(|m| m.len() != 3 + usize::from(hello.get("client").is_some()))
        || (hello.get("client").is_some() && client.is_none())
    {
        return connection::send(stream, &denied("wire_incompatible"));
    }
    {
        let group = authority.generation.as_ref().unwrap();
        let policy = group.consent.0.lock().unwrap();
        let mut state = authority.state.lock().unwrap();
        if !state.open() {
            return Ok(());
        }
        if client.as_ref().is_some_and(|(name, token)| {
            policy.denied.contains(name) || !group.panel_permits(name, token)
        }) {
            drop(state);
            drop(policy);
            return connection::send(stream, &denied("trust_denied"));
        }
        state.remembered =
            client
                .as_ref()
                .zip(state.trust.as_ref())
                .is_some_and(|((name, token), store)| {
                    !crate::trust::is_panel_name(name)
                        && !policy.ask_again.contains(name)
                        && crate::trust::Store::load(store).allowed(name, token)
                });
        state.approved = state.remembered;
        state.owner = Some((id, pid));
        state.client = client;
    }
    ctx.request_repaint();
    connection::send(
        stream,
        &json!({"binding":binding,"state":"approval_required"}),
    )?;
    let bind = json!({"wire":connection::WIRE,"bind":bind_nonce});
    let disconnect = json!({"wire":connection::WIRE,"binding":binding,"disconnect":bind_nonce});
    while authority.active() {
        let Some(request) = framing.poll(stream)? else {
            continue;
        };
        if request.get("disconnect").is_some() {
            if request == disconnect && authority.disconnect(true) {
                ctx.request_repaint();
                return connection::send(stream, &json!({"disconnected":true}));
            }
            connection::send(stream, &denied("unauthorized"))?;
            continue;
        }
        let authorized = {
            let state = authority.state.lock().unwrap();
            if !state.trust_valid() {
                drop(state);
                return connection::send(stream, &denied("trust_revoked"));
            }
            let open = state.open();
            // A bind may arrive after the loop's live check but after the
            // editor has denied or stopped this peer.
            if request == bind && !open {
                drop(state);
                return connection::send(stream, &denied("bridge_unavailable"));
            }
            state.approved && open
        };
        if request == bind {
            let reply = if authorized {
                json!({"binding":binding,"capability":capability})
            } else {
                json!({"state":"approval_required"})
            };
            connection::send(stream, &reply)?;
            continue;
        }
        if !authorized
            || request["wire"] != connection::WIRE
            || request["binding"] != *binding
            || request["capability"] != capability
            || request.as_object().is_none_or(|m| m.len() != 5)
        {
            connection::send(stream, &denied("unauthorized"))?;
            continue;
        }
        let extension =
            connection::operation_timeout(request["operation"].as_str().unwrap_or_default())
                .saturating_sub(connection::DEADLINE);
        let deadline = framing.deadline() + extension;
        let value = json!({"operation":request["operation"],"arguments":request["arguments"]});
        let (pending, state, result) =
            new_pending_authorized(value, deadline, Some(authority.clone()));
        if sender.try_send(pending).is_err() {
            connection::send(stream, &denied("busy"))?;
            continue;
        }
        ctx.request_repaint();
        loop {
            if let Some(reply) = state.take_reply_or_expire() {
                if !authority.authorized() {
                    return Ok(());
                }
                let reply = if serde_json::to_vec(&reply).map_or(true, |v| v.len() as u64 >= LIMIT)
                {
                    denied("response_too_large")
                } else {
                    reply
                };
                connection::send(stream, &reply)?;
                break;
            }
            if Instant::now() >= deadline {
                // Closing also preserves the one-outstanding-request bound if
                // the owner is busy and the expired request is still queued.
                return connection::send(stream, &denied("outcome_unknown"));
            }
            if !authority.active() || owner_sent_data_or_closed(stream)? {
                return Ok(());
            }
            let _ = result.recv_timeout(connection::POLL);
        }
    }
    Ok(())
}
