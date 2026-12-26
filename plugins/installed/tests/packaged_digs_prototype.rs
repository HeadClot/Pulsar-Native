//! PROTOTYPE (not for merging): does a packaged game keep the digging done in
//! the editor, which a level save puts in `.voxeledits` files beside it?
//!
//! cargo test --release -p installed_plugins --test packaged_digs_prototype -- --nocapture

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use installed_plugins::voxel_plugin;
use pulsar_content::ContentRoot;
use pulsar_core::TickMode;
use pulsar_game::standalone::{self, HeadlessHooks, HEADLESS_STEP};
use pulsar_game::tick::TickLoop;
use serde_json::json;
use voxel_plugin::voxel_component::{
    data::{VoxelBrushEdit, VoxelBrushOp, VoxelBrushShape},
    edit_files, VoxelTerrainComponent, VoxelTerrainLayersComponent,
};

#[path = "common/blueprint_game.rs"]
#[allow(dead_code)]
mod blueprint_game;
use blueprint_game::{component, level, object, package_loose, write};

#[test]
fn a_packaged_level_keeps_the_digs_in_its_edit_files() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write(
        &root.join("Pulsar.toml"),
        "[project]\nname = \"Digs\"\nengine_version = \"nightly\"\n",
    );
    write(
        &root.join("Pulsar/project.json"),
        r#"{ "startup_level": "scene/a.level", "levels": [] }"#,
    );
    engine_state::EngineContext::new().set_global();
    engine_state::set_project_path(root.display().to_string());

    let mut terrain = VoxelTerrainComponent::plane(512.0);
    for n in 0..500 {
        terrain.edits.push(
            0,
            VoxelBrushEdit {
                center: [f64::from(n % 25), 0.0, f64::from(n / 25)],
                radius: 0.4,
                shape: VoxelBrushShape::Sphere,
                op: VoxelBrushOp::Remove,
                material: 0,
                height: 0.0,
            },
        );
    }
    // The id only names the file.
    let instance = pulsar_world_registry::pulsar_scene_model::attachments::ComponentInstanceId(1);
    let level_path = root.join("scene/a.level");
    std::fs::create_dir_all(root.join("scene")).unwrap();
    let written = edit_files::write(&terrain.edits, instance, &level_path).unwrap();
    assert!(!written.is_empty(), "nothing was filed");
    let file = written[0].1.file.clone();
    for (grid, filed) in written {
        assert!(terrain.edits.file(grid, filed));
    }
    let objects = vec![object("ground", 0.0)];
    let components = json!({
        "ground": [
            component("VoxelTerrainComponent", serde_json::to_value(&terrain).unwrap()),
            component(
                "VoxelTerrainLayersComponent",
                serde_json::to_value(VoxelTerrainLayersComponent::flat(2.0)).unwrap(),
            ),
        ],
    });
    write(&level_path, &level(objects, components, json!({})));
    let size = std::fs::metadata(root.join(&file)).unwrap().len();
    println!("the editor's edit file: {file} ({size} bytes)");

    let out = tempfile::tempdir().unwrap();
    package_loose(root, out.path());
    let shipped = out.path().join("Content/assets").join(&file);
    println!("shipped: {} ({})", shipped.is_file(), shipped.display());
    let cooked = find(&out.path().join("Content"), "a.level");
    let cooked = std::fs::read_to_string(cooked).unwrap();
    let names = cooked.contains(&format!("assets/{file}"));
    println!("the packaged level names it: {names}");

    let content = ContentRoot::open(out.path().join("Content")).unwrap();
    content.install();
    let mut game = TickLoop::new(TickMode::Fixed { dt: HEADLESS_STEP }, 1);
    let loaded: Arc<Mutex<usize>> = Arc::default();
    let sink = loaded.clone();
    let hooks = HeadlessHooks {
        after_load: None,
        after_tick: Some(Box::new(move |game: &mut TickLoop, _| {
            std::thread::sleep(Duration::from_millis(20));
            let store = game.scene_store.read();
            for (_, terrain) in store.world.query::<&VoxelTerrainComponent>() {
                let edits = terrain.edits.len();
                *sink.lock().unwrap() = edits;
            }
        })),
    };
    let report = standalone::run_headless_with(&mut game, &content, 120, hooks).unwrap();
    println!("problems: {:?}", report.problems);
    let loaded = *loaded.lock().unwrap();
    println!("edits the packaged game has: {loaded} of 500");
    assert!(shipped.is_file() && names && loaded == 500);
}

fn find(folder: &Path, name: &str) -> std::path::PathBuf {
    let mut pending = vec![folder.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.file_name().is_some_and(|n| n == name) {
                return path;
            }
        }
    }
    panic!("no {name} was packaged");
}
