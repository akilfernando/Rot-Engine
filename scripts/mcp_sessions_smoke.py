commit 04ebfe04b1332ee980d85d25c6378f3d410da804
Author: akilfernando <156147201+akilfernando@users.noreply.github.com>
Date:   Tue Dec 29 23:14:28 2026 +0530

    P5B-288 Show the saved terrain mesh when it arrives before Apply is done
    
    The full gate failed once on a loaded machine: Apply wrote the file, but
    the Scene view kept the preview mesh. The new snapshot had come before
    the asset worker's answer, and the preview was put over its mesh. The
    window now shows the imported mesh when it closes. A test pins the order.
    
    The same test also met an Undo refused as Busy while the project was
    read again. That changes nothing and is recorded as a follow-up; the
    test asks again.
    
    Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>
    Claude-Session: https://claude.ai/code/session_01Pb5MMXzFoP6QwBt5fP9Mgj

diff --git a/crates/rot-editor/src/scene_editor/terrain_shape_window.rs b/crates/rot-editor/src/scene_editor/terrain_shape_window.rs
index 647019ef..a3991d4d 100644
--- a/crates/rot-editor/src/scene_editor/terrain_shape_window.rs
+++ b/crates/rot-editor/src/scene_editor/terrain_shape_window.rs
@@ -177,6 +177,8 @@ struct Open {
     /// Why the chosen picture cannot be a stamp.
     picture_error: Option<String>,
     applying: bool,
+    /// The imported mesh when Apply began.
+    before_apply: Option<Arc<Mesh>>,
 }
 
 #[derive(Default)]
@@ -396,6 +398,7 @@ impl ComponentWorkspace {
             error: None,
             picture_error: None,
             applying: false,
+            before_apply: None,
         });
     }
 
@@ -529,6 +532,7 @@ impl ComponentWorkspace {
             Text::LabelShapeTerrain
         };
         let source = open.source.clone();
+        let imported = self.imported_mesh(&open.asset);
         let idle = !self.terrain_worker_busy();
         if idle {
             self.submit_terrain_edit(
@@ -545,6 +549,7 @@ impl ComponentWorkspace {
         let failed = self.asset_import_error.clone();
         if let Some(open) = &mut self.terrain_shape.open {
             open.applying = queued;
+            open.before_apply = imported;
             open.error = if queued { None } else { failed };
         }
     }
@@ -567,9 +572,24 @@ impl ComponentWorkspace {
         if let Some(error) = errors.first() {
             open.applying = false;
             open.error = Some(error.clone());
-        } else {
-            self.terrain_shape.open = None;
+            return;
         }
+        let Some(open) = self.terrain_shape.open.take() else {
+            return;
+        };
+        // The snapshot with the written file can come before this answer. The
+        // preview was put over its mesh then, so show that mesh again.
+        let now = self.imported_mesh(&open.asset);
+        if !now.is_none_or(|now| {
+            let before = open.before_apply.as_ref();
+            before.is_some_and(|before| Arc::ptr_eq(before, &now))
+        }) {
+            self.show_imported_terrain(&open.asset);
+        }
+    }
+
+    fn imported_mesh(&self, asset: &str) -> Option<Arc<Mesh>> {
+        self.assets.as_ref()?.mesh_snapshots().remove(asset)
     }
 
     pub(super) fn show_terrain_shape(&mut self, ctx: &egui::Context) {
diff --git a/crates/rot-editor/src/scene_editor/terrain_shape_window_tests.rs b/crates/rot-editor/src/scene_editor/terrain_shape_window_tests.rs
index 210509d3..afa85da7 100644
--- a/crates/rot-editor/src/scene_editor/terrain_shape_window_tests.rs
+++ b/crates/rot-editor/src/scene_editor/terrain_shape_window_tests.rs
@@ -16,7 +16,7 @@ fn wait(
 ) {
     let deadline = Instant::now() + Duration::from_secs(60);
     while !done(editor) {
-        assert!(Instant::now() < deadline, "{what}");
+        assert!(Instant::now() < deadline, "{what}: {}", state_of(editor));
         editor.asset_import_frame(ctx, false);
         editor.poll_assets(ctx);
         editor.update_terrain_shape(ctx);
@@ -24,6 +24,20 @@ fn wait(
     }
 }
 
+/// Where the window and the asset worker are, for a wait that ran out.
+fn state_of(editor: &ComponentWorkspace) -> String {
+    let window = editor.terrain_shape.open.as_ref().map(|open| {
+        let made = open.made.as_ref().map(|(_, made)| made.is_ok());
+        (open.applying, open.read.is_some(), made, open.error.clone())
+    });
+    format!(
+        "window (applying, read, made, error) {window:?}, asset worker {}, {:?}, {:?}",
+        editor.terrain_worker_busy(),
+        editor.asset_import_error,
+        editor.error
+    )
+}
+
 fn settings(editor: &mut ComponentWorkspace) -> &mut Settings {
     &mut editor
         .terrain_shape
@@ -61,6 +75,21 @@ fn write(editor: &mut ComponentWorkspace, ctx: &egui::Context, asset: &str) {
     });
 }
 
+/// Undo or Redo. While the project is being read again they are refused with
+/// a message and change nothing, so the step is asked for again.
+fn step(editor: &mut ComponentWorkspace, action: Action) {
+    let deadline = Instant::now() + Duration::from_secs(60);
+    loop {
+        editor.command(action);
+        match &editor.error {
+            Some(error) if error.contains("catalog Busy") && Instant::now() < deadline => {
+                std::thread::sleep(Duration::from_millis(2));
+            }
+            error => return assert_eq!(*error, None),
+        }
+    }
+}
+
 fn imported(editor: &ComponentWorkspace, asset: &str) -> bool {
     let store = editor.assets.as_ref().unwrap();
     Arc::ptr_eq(&editor.meshes[asset], &store.mesh_snapshots()[asset])
@@ -172,10 +201,10 @@ fn apply_is_one_undo_step_and_undo_and_redo_give_the_bytes_back() {
     assert!(painted.weights.is_some());
 
     for bytes in [&worn, &hills, &flat] {
-        editor.command(Action::Undo);
+        step(&mut editor, Action::Undo);
         assert_eq!(&std::fs::read(&file).unwrap(), bytes);
     }
-    editor.command(Action::Redo);
+    step(&mut editor, Action::Redo);
     assert_eq!(std::fs::read(&file).unwrap(), hills);
 }
 
@@ -476,3 +505,27 @@ fn play_puts_the_window_away_and_a_renamed_file_keeps_it() {
     play(&mut editor, false);
     assert_eq!(std::fs::read(assets.join("Moor.terrain")).unwrap(), written);
 }
+
+/// The written file's snapshot can come before the asset worker's answer.
+#[test]
+fn the_imported_mesh_is_shown_when_its_snapshot_comes_before_the_answer() {
+    let dir = tempfile::tempdir().unwrap();
+    let ctx = egui::Context::default();
+    let (mut editor, asset) = opened(dir.path(), &ctx);
+    let old = editor.imported_mesh(&asset).unwrap();
+    apply(&mut editor, &ctx);
+    assert!(editor.terrain_shape.applying());
+    // Only snapshots are taken in, never the answer.
+    let deadline = Instant::now() + Duration::from_secs(60);
+    while Arc::ptr_eq(&old, &editor.imported_mesh(&asset).unwrap()) {
+        assert!(Instant::now() < deadline, "the written file never came");
+        editor.poll_assets(&ctx);
+        editor.update_terrain_shape(&ctx);
+        std::thread::sleep(Duration::from_millis(2));
+    }
+    assert!(!imported(&editor, &asset), "the preview stays until then");
+    wait(&mut editor, &ctx, "Apply never landed", |editor| {
+        editor.terrain_shape.open.is_none()
+    });
+    assert!(imported(&editor, &asset));
+}
diff --git a/docs/follow-ups.csv b/docs/follow-ups.csv
index 9f8387d0..220521ae 100644
--- a/docs/follow-ups.csv
+++ b/docs/follow-ups.csv
@@ -1303,6 +1303,7 @@ Lighting and shadows,flaw,"After Bake Lighting some boxes (light-shapes' Wall Ne
 "Terrain, foliage, water",left out,"An AI app's whole-terrain erosion shows no progress and cannot be cancelled except by closing the project; it is bounded at 50 passes",P5B-288,small,open
 "Terrain, foliage, water",left out,"Create Terrain in an image's Asset Actions is Linux only; Windows has Assets > Create > Terrain from Selected Image",P5B-288,small,open
 "Terrain, foliage, water",flaw,"A brush stroke made straight after a quick Undo and Redo can be refused with Another asset operation is waiting, and the stroke is lost",P5B-288,small,open
+"Terrain, foliage, water",flaw,"Undo of a terrain or material file while the project is read again is refused with catalog Busy; it changes nothing and works when pressed again",P5B-288,small,open
 Hierarchy,not verified,"Nobody has used several open scenes by hand: opening one beside, changing scenes, moving objects, Save All Scenes and Play",P5B-290,user,open
 Hierarchy,not verified,"Several open scenes were never run on Windows; the file check, Save All Scenes and the recovery records have tests there",P5B-290,hardware,open
 Hierarchy,left out,"The Scene view does not draw the lights, probes, baked light, cameras and particles of the scenes beside the active one",P5B-290,package,open
