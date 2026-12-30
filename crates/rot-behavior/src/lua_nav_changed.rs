//! The `on_nav_changed` callback: the walkable ground is not what it was.
use super::*;

impl Module {
    pub(crate) fn hears_nav_changed(&self) -> bool {
        self.on_nav_changed.is_some()
    }

    /// `on_nav_changed(transform, properties, host)`.
    pub(crate) fn invoke_nav_changed(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let callback = self.on_nav_changed.as_ref().expect("checked callback");
        self.last_attempt = attempt;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let pose = transform_table(&engine.lua, transform)?;
            engine.profile_callback(
                Profile::NavChanged,
                callback,
                Some(&self.source_hash),
                || callback.call::<()>((&pose, &self.props, &self.host)),
            )?;
            Ok(pose)
        };
        let output =
            invoke().map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                Phase::Update,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        read_transform(&output)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }
}
