//! Rot's owner-thread deadline and cancellation filter for Luau safepoints.

use std::cell::Cell;
use std::os::raw::c_int;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::{ExtraData, Lua, callback_error_ext};
use crate::Error;

/// Reason captured at the interrupt safepoint before handling the error.
#[derive(Clone, Copy)]
pub enum RotInterruptCause {
    Deadline,
    Cancelled,
}

pub(super) struct GuardedInterrupt {
    deadline: Rc<Cell<Option<Instant>>>,
    cancel: Arc<AtomicBool>,
    closing_play: Rc<Cell<bool>>,
    on_stop: Rc<dyn Fn(RotInterruptCause) -> Error>,
}

impl GuardedInterrupt {
    #[inline(always)]
    fn cause(&self) -> Option<RotInterruptCause> {
        if self
            .deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            Some(RotInterruptCause::Deadline)
        } else if self.cancel.load(Ordering::Relaxed) && !self.closing_play.get() {
            Some(RotInterruptCause::Cancelled)
        } else {
            None
        }
    }
}

impl Lua {
    /// Installs Rot's concrete interrupt filter. Only an observed stop enters the
    /// normal protected callback route. The handler is never called from an
    /// unprotected safepoint and receives the sampled cause without rechecking it.
    #[doc(hidden)]
    pub fn set_rot_guarded_interrupt(
        &self,
        deadline: Rc<Cell<Option<Instant>>>,
        cancel: Arc<AtomicBool>,
        closing_play: Rc<Cell<bool>>,
        on_stop: impl Fn(RotInterruptCause) -> Error + 'static,
    ) {
        let lua = self.lock();
        let extra = lua.extra.get();
        unsafe {
            if let Some(handle) = (*extra).interrupt_handle.take() {
                handle.invalidate();
            }
            let _old_callback = (*extra).interrupt_callback.take();
            let _old_guard = (*extra).rot_guarded_interrupt.replace(GuardedInterrupt {
                deadline,
                cancel,
                closing_play,
                on_stop: Rc::new(on_stop),
            });
            (*ffi::lua_callbacks(lua.main_state())).interrupt = Some(Self::rot_guarded_interrupt_proc);
        }
    }

    unsafe extern "C-unwind" fn rot_guarded_interrupt_proc(state: *mut ffi::lua_State, gc: c_int) {
        if gc >= 0 {
            return;
        }
        // This path is restricted to owned, non-Send Luau VMs. Callback userdata
        // belongs to ExtraData, shared by the main thread and its coroutines.
        // The filter performs only concrete clock/cell reads; it never touches
        // the stack or calls Lua/user code. No borrow survives into the slow path.
        let extra = ExtraData::get(state);
        let Some(cause) = (*extra)
            .rot_guarded_interrupt
            .as_ref()
            .and_then(GuardedInterrupt::cause)
        else {
            return;
        };
        callback_error_ext(state, extra, false, |extra, _| {
            if let Some(handler) = (*extra)
                .rot_guarded_interrupt
                .as_ref()
                .map(|guard| guard.on_stop.clone())
            {
                if Rc::strong_count(&handler) <= 2 {
                    return Err(handler(cause));
                }
            }
            Ok(())
        });
    }
}
