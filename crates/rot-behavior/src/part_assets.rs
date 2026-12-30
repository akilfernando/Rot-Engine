//! What only World Parts use, held while they are in the game.
//!
//! The runtime does not know what a part's pictures are. Its host gives the
//! engine a [`PartAssets`], which reads them on the thread that makes the
//! part ready, and asks the runtime after each tick what to hold with
//! [`crate::Runtime::world_part_content`].
use std::any::Any;
use std::sync::Arc;

/// What a host read for one part, dropped when the part leaves.
pub type PartContent = Arc<dyn Any + Send + Sync>;

/// Reads what a part uses and the rest of the game does not.
pub trait PartAssets: Send + Sync {
    /// Read it for the scene file `scene`. Called on another thread, before
    /// the tick that places the part. A part whose content cannot be read is
    /// left out with `Err` as the reason. What is read must not change what
    /// a tick does: only that it is there is certain.
    fn load(&self, scene: &str) -> Result<PartContent, String>;
}

impl crate::Engine {
    /// Read the content of the World Parts of every later scene with
    /// `assets`.
    pub fn set_part_assets(&mut self, assets: Option<Arc<dyn PartAssets>>) {
        self.part_assets = assets;
    }
}
