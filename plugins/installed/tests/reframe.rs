//! An Earth and a Moon at their real sizes and distance, and the switch of
//! which of them stands still, with a character and a crate on the Earth and a
//! ship in space: nothing on it moves, and the ship flies on.

use std::time::{Duration, Instant};

use engine_backend::scene::{SceneWorldExt, SpawnObject, Transform};
use glam::{DQuat, DVec3, EulerRot};
use installed_plugins::{physics_plugin, voxel_plugin};
use physics_plugin::{
    CharacterControllerComponent, ColliderComponent, Reframe, RigidBodyComponent,
};
use pulsar_events::{EventHub, FlushPoint};
use pulsar_scenedb::{Entity, World};
use pulsar_world_registry::{attach_value, tick_live_components, ComponentRuntimeState};
use voxel_plugin::voxel_component::{
    runtime::wait_for_voxel_worlds, VoxelTerrainComponent, VoxelTerrainLayersComponent,
};

const EARTH: f64 = 6_371_000.0;
const MOON: f64 = 1_737_400.0;
const APART: f64 = 384_400_000.0;
/// The Moon's real speed round the Earth, m/s.
const ORBIT: f64 = 1022.0;
const DT: f64 = 1.0 / 60.0;

struct Level {
    world: World,
    state: ComponentRuntimeState,
    hub: EventHub,
    objects: usize,
}

impl Level {
    fn object(&mut self, position: DVec3) -> Entity {
        self.objects += 1;
        let name = format!("Object {}", self.objects);
        let object = self
            .world
            .spawn_object(SpawnObject::new(&name).with_id(&name))
            .unwrap();
        self.place(object, position, DQuat::IDENTITY);
        object
    }

    fn place(&mut self, object: Entity, position: DVec3, rotation: DQuat) {
        let mut transform = self.world.get_mut::<Transform>(object).unwrap();
        let (y, x, z) = rotation.to_euler(EulerRot::YXZ);
        let transform = transform.get_mut();
        transform.position = position.to_array();
        transform.rotation = [
            x.to_degrees() as f32,
            y.to_degrees() as f32,
            z.to_degrees() as f32,
        ];
    }

    fn at(&self, object: Entity) -> DVec3 {
        DVec3::from_array(self.world.get::<Transform>(object).unwrap().load().position)
    }

    fn turn(&self, object: Entity) -> DQuat {
        let [x, y, z] = self
            .world
            .get::<Transform>(object)
            .unwrap()
            .load()
            .rotation
            .map(|degrees| f64::from(degrees).to_radians());
        DQuat::from_euler(EulerRot::YXZ, y, x, z)
    }

    fn planet(&mut self, position: DVec3, radius: f64, gravity: f32) -> Entity {
        let object = self.object(position);
        let mut ball = VoxelTerrainComponent::planet(radius);
        ball.voxel_size = 0.5;
        ball.gravity = gravity;
        ball.gravity_reach = 1.5;
        attach_value(&mut self.world, object, ball).unwrap();
        attach_value(
            &mut self.world,
            object,
            VoxelTerrainLayersComponent::flat(0.0),
        )
        .unwrap();
        object
    }

    fn body(&mut self, position: DVec3, body: RigidBodyComponent) -> Entity {
        let object = self.object(position);
        attach_value(&mut self.world, object, body).unwrap();
        let collider = ColliderComponent {
            half_extents: [0.5; 3],
            ..ColliderComponent::default()
        };
        attach_value(&mut self.world, object, collider).unwrap();
        object
    }

    /// One frame; how long the tick and the simulation behind it took.
    fn frame(&mut self) -> Duration {
        let started = Instant::now();
        tick_live_components(&mut self.world, &self.hub, DT as f32, 1, &mut self.state);
        self.hub.flush(FlushPoint::AfterSystems);
        physics_plugin::wait_idle(&self.state);
        let took = started.elapsed();
        // The ground a body needs is read off the frame.
        std::thread::sleep(Duration::from_millis(2));
        took
    }
}

/// Where a planet is: its middle and how it is turned.
#[derive(Clone, Copy)]
struct Placed {
    at: DVec3,
    turn: DQuat,
}

impl Placed {
    fn local(&self, p: DVec3) -> DVec3 {
        self.turn.inverse() * (p - self.at)
    }
}

#[test]
fn switching_which_planet_stands_still() {
    let mut level = Level {
        world: World::new(),
        state: ComponentRuntimeState::default(),
        hub: EventHub::new(),
        objects: 0,
    };
    let moon_at = DVec3::new(APART, 0.0, 0.0);
    let orbit = DVec3::new(0.0, 0.0, ORBIT);
    let earth = level.planet(DVec3::ZERO, EARTH, 9.81);
    let moon = level.planet(moon_at, MOON, 1.62);
    let started = Instant::now();
    assert!(wait_for_voxel_worlds(
        &mut level.world,
        Duration::from_secs(600)
    ));
    println!(
        "both planets built in {:.1} s",
        started.elapsed().as_secs_f32()
    );

    let top = DVec3::new(0.0, EARTH, 0.0);
    let crate_ = level.body(
        top + DVec3::new(3.0, 1.5, 0.0),
        RigidBodyComponent::default(),
    );
    let walker = level.object(top + DVec3::new(0.0, 2.0, 0.0));
    attach_value(
        &mut level.world,
        walker,
        CharacterControllerComponent::default(),
    )
    .unwrap();
    let ship_velocity = [100.0_f32, 0.0, 0.0];
    let ship = level.body(
        DVec3::new(0.0, EARTH * 3.0, 0.0),
        RigidBodyComponent {
            linear_velocity: ship_velocity,
            gravity_scale: 0.0,
            linear_damping: 0.0,
            ..RigidBodyComponent::default()
        },
    );

    // The Earth is still; the Moon goes round it.
    let mut moon_now = Placed {
        at: moon_at,
        turn: DQuat::IDENTITY,
    };
    let mut times = Vec::new();
    for _ in 0..240 {
        moon_now.at += orbit * DT;
        level.place(moon, moon_now.at, moon_now.turn);
        times.push(level.frame());
    }
    let still_earth = Placed {
        at: DVec3::ZERO,
        turn: DQuat::IDENTITY,
    };
    let crate_was = still_earth.local(level.at(crate_));
    let walker_was = still_earth.local(level.at(walker));
    let ship_was = level.at(ship);
    println!("before: crate {crate_was:.3}, character {walker_was:.3} above the Earth's middle");

    // Switch: the Moon stands still, turned by 30 degrees about its middle,
    // and everything is put where it is as seen from it.
    let rotation = DQuat::from_rotation_z(30.0_f64.to_radians());
    let translation = moon_now.at - rotation * moon_now.at;
    let moved = |p: DVec3| rotation * p + translation;
    let objects = [earth, moon, crate_, walker, ship];
    let before: Vec<(Entity, DVec3)> = objects.iter().map(|&o| (o, level.at(o))).collect();
    let change = Reframe {
        rotation,
        translation,
        velocity: orbit,
        spin: DVec3::ZERO,
        about: moon_now.at,
        still: moon,
    };
    // All are turned with it: the bodies as they lie on their ground.
    for &(object, at) in &before {
        let turn = rotation * level.turn(object);
        level.place(object, moved(at), turn);
    }
    physics_plugin::reframe(&mut level.world, &mut level.state, change);
    let mut earth_now = Placed {
        at: moved(DVec3::ZERO),
        turn: rotation,
    };
    // What was still now goes back the way the Moon went.
    let earth_goes = rotation * -orbit;
    let ship_start = level.at(ship);
    let ship_goes = rotation * (glam::Vec3::from_array(ship_velocity).as_dvec3() - orbit);
    let mut off = (0.0_f64, 0.0_f64, 0.0_f64);
    for frame in 1..=240 {
        earth_now.at += earth_goes * DT;
        level.place(earth, earth_now.at, earth_now.turn);
        times.push(level.frame());
        let crate_off = earth_now.local(level.at(crate_)).distance(crate_was);
        let walker_off = earth_now.local(level.at(walker)).distance(walker_was);
        let flown = level.at(ship) - ship_start;
        let ship_off = flown.distance(ship_goes * (f64::from(frame) * DT));
        off = (
            off.0.max(crate_off),
            off.1.max(walker_off),
            off.2.max(ship_off),
        );
        if [1, 2, 10, 60, 240].contains(&frame) {
            println!(
                "frame {frame:>3} after: crate off {crate_off:.3} m, character off {walker_off:.3} m, \
                 ship off {ship_off:.3} m (flown {:.1} m)",
                flown.length()
            );
        }
    }
    println!(
        "worst after the switch: crate {:.3} m, character {:.3} m, ship {:.3} m",
        off.0, off.1, off.2
    );
    assert!(off.0 < 0.05, "the crate moved {} m", off.0);
    assert!(off.1 < 0.05, "the character moved {} m", off.1);
    // It is shown up to two frames late, at 1027 m/s.
    assert!(off.2 < 40.0, "the ship is {} m behind", off.2);
    let ship_speed = level
        .world
        .get::<Transform>(ship)
        .map(|_| level.at(ship).distance(ship_was));
    println!("ship from where it was: {ship_speed:?}");
    times.sort();
    println!(
        "tick + physics a frame: median {:.2} ms, worst {:.2} ms",
        times[times.len() / 2].as_secs_f64() * 1000.0,
        times[times.len() - 1].as_secs_f64() * 1000.0
    );
}
