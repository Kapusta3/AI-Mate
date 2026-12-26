use crate::{animation::Clip, avatar::Transform};
use glam::{Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct Playback {
    pub name: String,
    pub clip: Option<Arc<Clip>>,
    pub once: bool,
    pub fade: f32,
}
impl Playback {
    fn is_stationary_loop(&self) -> bool {
        if self.once {
            return false;
        }
        let Some(root) = self.clip.as_ref().map(|clip| &clip.root) else {
            return true;
        };
        root.first().is_none_or(|first| {
            root.iter().all(|sample| {
                let offset = sample.p - first.p;
                Vec3::new(offset.x, 0., offset.z).length_squared() <= 0.1f32.powi(2)
                    && first.q.angle_between(sample.q) <= 10f32.to_radians()
            })
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.name == other.name
            && self.once == other.once
            && match (&self.clip, &other.clip) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }

    fn sample(&self, time: f32, rest: &[Transform], pose: &mut [Transform]) {
        pose.copy_from_slice(rest);
        if let Some(clip) = &self.clip {
            clip.sample(time, pose);
        }
    }
}

#[derive(Clone, Copy)]
struct Motion {
    position: Vec3,
    rotation: Vec3,
}
impl Motion {
    fn between(from: Transform, to: Transform, dt: f32) -> Self {
        Self {
            position: (to.p - from.p) / dt,
            rotation: rotation_delta(to.q, from.q) / dt,
        }
    }
}
#[derive(Clone, Copy)]
struct Offset {
    position: Vec3,
    rotation: Vec3,
    velocity: Motion,
}
fn rotation_delta(to: Quat, from: Quat) -> Vec3 {
    let q = (to * from.inverse()).normalize();
    if q.w < 0. {
        (-q).to_scaled_axis()
    } else {
        q.to_scaled_axis()
    }
}
struct Transition {
    elapsed: f32,
    duration: f32,
    offsets: Vec<Offset>,
}
impl Transition {
    fn new(
        from: &[Transform],
        source_velocity: &[Motion],
        to: &[Transform],
        next: &[Transform],
        interval: f32,
        duration: f32,
    ) -> Self {
        let offsets = from
            .iter()
            .zip(source_velocity)
            .zip(to.iter().zip(next))
            .map(|((&a, &vel), (&b, &future))| {
                let incoming = Motion::between(b, future, interval);
                let d = b.p.distance(a.p);
                let r = rotation_delta(a.q, b.q);
                // Bound extrapolation so short stops cannot throw limbs beyond the motion.
                let position =
                    (vel.position - incoming.position).clamp_length_max(d * 2. / duration + 0.12);
                let rotation = (vel.rotation - incoming.rotation)
                    .clamp_length_max(r.length() * 2. / duration + 1.);
                Offset {
                    position: a.p - b.p,
                    rotation: r,
                    velocity: Motion { position, rotation },
                }
            })
            .collect();
        Self {
            elapsed: 0.,
            duration,
            offsets,
        }
    }
    fn apply(&self, pose: &mut [Transform]) {
        let t = (self.elapsed / self.duration).clamp(0., 1.);
        let remaining = 1. - t;
        let weight = remaining.powi(3) * (1. + 3. * t + 6. * t * t);
        let velocity = self.elapsed * remaining.powi(3);
        for (transform, offset) in pose.iter_mut().zip(&self.offsets) {
            transform.p += offset.position * weight + offset.velocity.position * velocity;
            transform.q = (Quat::from_scaled_axis(
                offset.rotation * weight + offset.velocity.rotation * velocity,
            ) * transform.q)
                .normalize();
        }
    }
}

pub struct Mixer {
    pub root_delta: crate::root_motion::Delta,
    stationary_loop: bool,
    current: Playback,
    previous_motion: Vec<Motion>,
    pub pose: Vec<Transform>,
    rest: Vec<Transform>,
    sample: Vec<Transform>,
    return_pose: Vec<Transform>,
    return_blend: Option<(Playback, f32)>,
    transition: Option<Transition>,
    time: f32,
    finished: bool,
}
impl Mixer {
    pub fn new(rest: Vec<Transform>) -> Self {
        Self {
            current: Playback::default(),
            root_delta: Default::default(),
            stationary_loop: true,
            previous_motion: vec![
                Motion {
                    position: Vec3::ZERO,
                    rotation: Vec3::ZERO
                };
                rest.len()
            ],
            pose: rest.clone(),
            sample: rest.clone(),
            return_pose: rest.clone(),
            return_blend: None,
            rest,
            transition: None,
            time: 0.,
            finished: false,
        }
    }
    pub fn active_clip(&self) -> Option<&Clip> {
        self.current.clip.as_deref()
    }
    pub fn timeline(&self) -> (usize, usize, f32, f32) {
        let Some(c) = self.active_clip() else { return (0,0,0.,0.) };
        ((self.time*c.rate).round() as usize, (c.duration*c.rate).round() as usize, self.time, c.duration)
    }
    pub fn seek(&mut self, frame: usize) {
        let Some(c) = self.active_clip() else { return };
        self.time = (frame as f32 / c.rate).min(c.duration);
        self.current.sample(self.time, &self.rest, &mut self.pose);
        self.transition = None;
        self.return_blend = None;
        self.finished = false;
        self.root_delta = Default::default();
    }
    pub fn playing(&self) -> &str {
        &self.current.name
    }
    pub fn finished(&self) -> bool {
        self.finished
    }
    pub fn restores_heading(&self, base: &str) -> bool {
        self.stationary_loop && self.playing() == base
    }
    /// A seated loop can include deliberate turns. Keep the current cycle's
    /// turn, but discard any heading left by earlier cycles or one-shot clips.
    pub fn seated_heading(&self, base: &str) -> Option<Quat> {
        if self.current.once || self.playing() != base {
            return None;
        }
        let clip = self.active_clip()?;
        Some(clip.motion(0., self.time, true).q)
    }

    pub fn transitioning(&self) -> bool {
        self.transition.is_some()
    }
    fn blend(&mut self, base: f32, height: f32, cap: f32) {
        self.current.sample(self.time, &self.rest, &mut self.sample);
        let distance = self
            .pose
            .iter()
            .zip(&self.sample)
            .map(|(a, b)| {
                let turn = rotation_delta(a.q, b.q).length() / 5.5;
                let travel = a.p.distance(b.p) / (height.abs().max(0.1) * 1.6);
                turn.max(travel)
            })
            .fold(0., f32::max);
        let duration = base.max(distance).min(1.0).min(cap).max(0.025);
        const INTERVAL: f32 = 1. / 120.;
        let mut future = self.rest.clone();
        let delta = self.current.clip.as_ref().map_or(INTERVAL, |c| {
            INTERVAL.min((c.duration - self.time).max(0.0001))
        });
        self.current
            .sample(self.time + delta, &self.rest, &mut future);
        self.transition = Some(Transition::new(
            &self.pose,
            &self.previous_motion,
            &self.sample,
            &future,
            delta,
            duration,
        ));
    }
    pub fn step(
        &mut self,
        request: Option<Playback>,
        dt: f32,
        min_fade: f32,
        height: f32,
        return_to: Option<(Playback, f32)>,
    ) -> bool {
        let dt = dt.clamp(0., 0.1);
        self.root_delta = Default::default();
        let changed = request.as_ref().is_some_and(|p| !self.current.same(p));
        if let Some(next) = request.filter(|_| changed) {
            let fade = next.fade.max(self.current.fade).max(min_fade);
            self.stationary_loop = next.is_stationary_loop();
            self.current = next;
            self.time = 0.;
            self.finished = false;
            self.return_blend = None;
            let cap = self.current.clip.as_ref().map_or(1., |c| {
                c.duration * if self.current.once { 0.45 } else { 0.65 }
            });
            self.blend(fade, height, cap);
            // Preserve the last displayed pose on the frame where a new clip becomes available.
            return false;
        }
        let mut finished_now = false;
        let mut wrapped = false;
        if let Some(clip) = &self.current.clip {
            self.root_delta = clip.motion(self.time, dt, self.current.once);
            self.time += dt;
            if self.time >= clip.duration {
                if self.current.once {
                    self.time = clip.duration;
                    finished_now = !self.finished;
                    self.finished = true;
                } else {
                    let cap = (clip.duration * 0.35).min(0.32);
                    self.time = self.time.rem_euclid(clip.duration);
                    if clip.root.is_empty() {
                        self.blend(min_fade.min(0.22), height, cap);
                        wrapped = true;
                    }
                }
            }
        }
        self.current.sample(self.time, &self.rest, &mut self.sample);
        if let Some(transition) = &mut self.transition {
            if !wrapped {
                transition.elapsed += dt;
            }
            transition.apply(&mut self.sample);
            if transition.elapsed >= transition.duration {
                self.transition = None;
            }
        }
        if self.return_blend.is_none()
            && let Some((base, fade)) = return_to
            && self.current.once
            && self.current.name != base.name
            && let Some(clip) = &self.current.clip
        {
            let remaining = clip.duration - self.time;
            let limit = fade.min(clip.duration * 0.45);
            if remaining > 0. && remaining < limit {
                self.return_blend = Some((base, (remaining + dt).min(limit)));
            }
        }
        if let (Some((base, duration)), Some(clip)) = (&self.return_blend, &self.current.clip) {
            let elapsed = self.time - (clip.duration - duration);
            let base_time = base
                .clip
                .as_ref()
                .map_or(0., |c| elapsed.rem_euclid(c.duration));
            base.sample(base_time, &self.rest, &mut self.return_pose);
            let t = (elapsed / duration).clamp(0., 1.);
            let weight = t * t * (3. - 2. * t);
            let other = base.clip.as_ref().map_or_else(Default::default, |c| {
                c.motion(
                    (elapsed - dt).max(0.).rem_euclid(c.duration),
                    dt.min(elapsed.max(0.)),
                    false,
                )
            });
            self.root_delta = self.root_delta.blend(other, weight);
            for (pose, target) in self.sample.iter_mut().zip(&self.return_pose) {
                pose.p = pose.p.lerp(target.p, weight);
                pose.q = pose.q.slerp(target.q, weight);
                pose.s = pose.s.lerp(target.s, weight);
            }
            if finished_now {
                self.sample.copy_from_slice(&self.return_pose);
                self.current = self.return_blend.take().unwrap().0;
                self.stationary_loop = self.current.is_stationary_loop();
                self.time = base_time;
                self.finished = false;
                self.transition = None;
            }
        }
        if dt > 0. {
            for ((vel, &before), &after) in self
                .previous_motion
                .iter_mut()
                .zip(&self.pose)
                .zip(&self.sample)
            {
                *vel = Motion::between(before, after, dt);
            }
        }
        std::mem::swap(&mut self.pose, &mut self.sample);
        finished_now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn transform(x: f32) -> Transform {
        Transform {
            p: Vec3::X * x,
            q: Quat::IDENTITY,
            s: Vec3::ONE,
        }
    }
    fn clip(name: &str, start: f32, end: f32, once: bool) -> Playback {
        Playback {
            name: name.into(),
            clip: Some(Arc::new(Clip {
                root: vec![],
                automatic: None,
                body: vec![],
                preset: None,
                duration: 1.,
                rate: 1.,
                tracks: vec![(0, vec![transform(start), transform(end)])],
            })),
            once,
            fade: 0.25,
        }
    }
    #[test]
    fn rest_chin_does_not_accumulate_turns() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let avatar = crate::avatar::load(&root.join("assets/models/inka.vrm")).unwrap();
        let path = root.join("mods/sit-on-edge/assets/Rest_Chin.fbx");
        let clip = crate::animation::load(&path, &avatar.rig, &serde_json::Value::Null)
            .unwrap().automatic.unwrap();
        let mut mixer = Mixer::new(avatar.rig.base.clone());
        let mut seat = Playback { name: "seat".into(), ..Default::default() };
        seat.clip = Some(clip.clone());
        mixer.step(Some(seat), 0., 0., 1., None);
        let mut root = crate::root_motion::Delta {
            q: Quat::from_rotation_y(12f32.to_radians()), ..Default::default()
        };
        let dt = 1. / 60.;
        let mut wraps = 0;
        let mut since_return = 0.;
        for _ in 0..((clip.duration * 2. + 0.6) / dt).ceil() as usize {
            let time = mixer.time;
            mixer.step(None, dt, 0., 1., None);
            if mixer.time < time {
                wraps += 1;
                since_return = 0.;
            }
            root = root.then(mixer.root_delta);
            let target = mixer.seated_heading("seat").unwrap();
            root.face_seated(target, dt);
            since_return += dt;
            if since_return > 0.5 {
                assert!(root.q.angle_between(target) < 0.005);
            }
        }
        assert!(wraps >= 2);
    }

    #[test]
    fn seated_loop_returns_to_front_after_gestures_and_wraps() {
        use crate::root_motion::Delta;
        let mut mixer = Mixer::new(vec![transform(0.)]);
        let mut sit = clip("sit", 0., 0., false);
        let turn = Quat::from_rotation_y(0.35);
        Arc::get_mut(sit.clip.as_mut().unwrap()).unwrap().root = vec![
            Delta::default(), Delta::default(), Delta { q: turn, ..Default::default() },
        ];
        Arc::get_mut(sit.clip.as_mut().unwrap()).unwrap().rate = 2.;
        let mut gesture = sit.clone();
        gesture.once = true;
        mixer.step(Some(gesture), 0., 0., 1., None);
        let mut object = Delta { p: Vec3::X, ..Default::default() };
        for _ in 0..32 {
            mixer.step(None, 1. / 32., 0., 1., None);
            assert!(mixer.seated_heading("sit").is_none());
            object = object.then(mixer.root_delta);
        }
        assert!(object.q.angle_between(turn) < 0.001);
        mixer.step(Some(sit), 0., 0., 1., None);
        for i in 1..=80 {
            let dt = 1. / 32.;
            mixer.step(None, dt, 0., 1., None);
            object = object.then(mixer.root_delta);
            object.face_seated(mixer.seated_heading("sit").unwrap(), dt);
            if i == 1 {
                assert!(object.q.angle_between(Quat::IDENTITY) > 0.1);
            }
            if i % 32 == 16 {
                assert!(object.q.angle_between(Quat::IDENTITY) < 0.002);
            }
            if i % 32 == 31 {
                assert!(object.q.angle_between(Quat::IDENTITY) > 0.3);
            }
            assert_eq!(object.p, Vec3::X);
        }
    }

    #[test]
    fn returning_to_idle_restores_heading_without_resetting_position() {
        use crate::root_motion::Delta;
        let mut mixer = Mixer::new(vec![transform(0.)]);
        let idle = clip("idle", 0., 0., false);
        let mut dance = clip("dance", 0., 0., true);
        Arc::get_mut(dance.clip.as_mut().unwrap()).unwrap().root = vec![
            Delta::default(),
            Delta {
                p: Vec3::Z,
                q: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            },
        ];
        mixer.step(Some(dance), 0.05, 0.12, 1., None);
        let mut object = Delta::default();
        for _ in 0..20 {
            mixer.step(None, 0.05, 0.12, 1., None);
            assert!(!mixer.restores_heading("idle"));
            object = object.then(mixer.root_delta);
        }
        assert!(object.q.angle_between(Quat::IDENTITY) > 1.);
        let position = object.p;
        mixer.step(Some(idle), 0.05, 0.12, 1., None);
        assert!(mixer.restores_heading("idle"));
        object.restore_heading(0.05);
        assert!(object.q.angle_between(Quat::IDENTITY) > 0.5);
        for _ in 0..10 {
            object.restore_heading(0.05);
        }
        assert_eq!(object.q, Quat::IDENTITY);
        assert_eq!(object.p, position);
    }

    #[test]
    fn root_motion_is_continuous_across_wraps_and_stops_once() {
        use crate::root_motion::Delta;
        for once in [false, true] {
            let mut mixer = Mixer::new(vec![transform(0.)]);
            let mut play = clip("walk", 0., 0., once);
            Arc::get_mut(play.clip.as_mut().unwrap()).unwrap().root = vec![
                Delta::default(),
                Delta {
                    p: Vec3::Z,
                    q: Quat::IDENTITY,
                },
            ];
            mixer.step(Some(play), 0.05, 0., 1., None);
            assert!(!mixer.restores_heading("walk"));
            let mut total = mixer.root_delta;
            for _ in 0..45 {
                mixer.step(None, 0.05, 0., 1., None);
                total = total.then(mixer.root_delta);
            }
            assert!((total.p.z - if once { 1. } else { 2.25 }).abs() < 1e-5);
            mixer.step(Some(Playback::default()), 0.05, 0., 1., None);
            assert_eq!(mixer.root_delta, Delta::default());
        }
    }
    #[test]
    fn pending_clip_keeps_playing_and_interruptions_keep_pose() {
        let mut mixer = Mixer::new(vec![transform(0.)]);
        mixer.step(Some(clip("first", 0., 1., false)), 0.016, 0.25, 1., None);
        for _ in 0..22 {
            mixer.step(None, 0.016, 0.25, 1., None);
        }
        let before = mixer.pose[0].p.x;
        mixer.step(None, 0.016, 0.25, 1., None);
        assert!(mixer.pose[0].p.x > before);
        let before = mixer.pose[0].p.x;
        mixer.step(Some(clip("second", 2., 3., true)), 0.016, 0.25, 1., None);
        assert_eq!(before, mixer.pose[0].p.x);
        for _ in 0..5 {
            mixer.step(None, 0.016, 0.25, 1., None);
        }
        let blended = mixer.pose[0].p.x;
        mixer.step(Some(clip("third", -1., 0., false)), 0.016, 0.25, 1., None);
        assert_eq!(blended, mixer.pose[0].p.x);
    }
    #[test]
    fn loop_seam_and_play_once_do_not_jump_to_first_frame() {
        let mut mixer = Mixer::new(vec![transform(0.)]);
        mixer.step(Some(clip("loop", 0., 1., false)), 0.01, 0.25, 1., None);
        for _ in 0..99 {
            mixer.step(None, 0.01, 0.25, 1., None);
        }
        let before = mixer.pose[0].p.x;
        for _ in 0..3 {
            mixer.step(None, 0.01, 0.25, 1., None);
            assert!((mixer.pose[0].p.x - before).abs() < 0.15);
        }
        mixer.step(Some(clip("once", 2., 3., true)), 0.01, 0.25, 1., None);
        let mut completions = 0;
        for _ in 0..120 {
            if mixer.step(None, 0.01, 0.25, 1., None) {
                completions += 1;
            }
        }
        assert_eq!(completions, 1);
        assert!((mixer.pose[0].p.x - 3.).abs() < 1e-4);
    }

    #[test]
    fn rise_blends_into_moving_idle_before_completion() {
        let mut mixer = Mixer::new(vec![transform(0.)]);
        let idle = clip("idle", 1., 2., false);
        let rise = clip("rise", 0., 0., true);
        let return_to = Some((idle.clone(), 0.6));
        mixer.step(Some(rise.clone()), 0.01, 0.25, 1., return_to.clone());
        for _ in 0..80 {
            assert!(!mixer.step(Some(rise.clone()), 0.01, 0.25, 1., return_to.clone()));
        }
        assert_eq!(mixer.playing(), "rise");
        assert!(mixer.pose[0].p.x > 0.5);
        let mut completions = 0;
        for _ in 0..22 {
            completions += usize::from(mixer.step(None, 0.01, 0.25, 1., return_to.clone()));
        }
        assert_eq!(completions, 1);
        assert_eq!(mixer.playing(), "idle");
        let before = mixer.pose[0].p.x;
        mixer.step(Some(idle), 0.01, 0.25, 1., None);
        assert!((mixer.pose[0].p.x - before - 0.01).abs() < 1e-4);
    }

    #[test]
    fn bundled_clips_transition_without_replacing_the_current_pose() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let avatar = crate::avatar::load(&root.join("models/alma.vrm")).unwrap();
        let playback = |name, relative| {
            let clip =
                crate::animation::load(&root.join(relative), &avatar.rig, &serde_json::Value::Null)
                    .unwrap();
            Playback {
                name: String::from(name),
                clip: Some(Arc::new(clip)),
                once: false,
                fade: 0.25,
            }
        };
        let mut mixer = Mixer::new(avatar.rig.base.clone());
        mixer.step(
            Some(playback("idle", "animations/idle/Idle.fbx")),
            1. / 60.,
            0.25,
            1.,
            None,
        );
        for _ in 0..40 {
            mixer.step(None, 1. / 60., 0.25, 1., None);
        }
        let current: Vec<_> = mixer.pose.iter().map(|t| t.matrix()).collect();
        mixer.step(
            Some(playback("gesture", "../mods/idle-variations/assets/[ready] Stretch.fbx")),
            1. / 60.,
            0.25,
            1.,
            None,
        );
        assert!(
            mixer
                .pose
                .iter()
                .zip(&current)
                .all(|(joint, matrix)| joint.matrix() == *matrix)
        );
        for _ in 0..80 {
            mixer.step(None, 1. / 60., 0.25, 1., None);
            assert!(mixer.pose.iter().all(|joint| joint.matrix().is_finite()));
        }
        assert!(
            mixer
                .pose
                .iter()
                .zip(&current)
                .any(|(joint, matrix)| joint.matrix() != *matrix)
        );
    }
}
