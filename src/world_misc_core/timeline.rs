//! Clock-driven attribute tracks and timeline markers.
use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackError {
    Empty,
    Unordered,
    TooManyAtTick(i32),
    InvalidPeriod,
    KeyframeOutsidePeriod(i32),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe<A> {
    pub ticks: i32,
    pub value: A,
}
type Easing = Arc<dyn Fn(f32) -> f32 + Send + Sync>;
type Interpolation<A> = Arc<dyn Fn(f32, &A, &A) -> A + Send + Sync>;
type Modifier<V, A> = Arc<dyn Fn(V, &A) -> V + Send + Sync>;

#[derive(Clone)]
pub struct AttributeTrack<V, A = V> {
    keyframes: Arc<[Keyframe<A>]>,
    easing: Easing,
    lerp: Interpolation<A>,
    modifier: Modifier<V, A>,
}
impl<V, A> AttributeTrack<V, A> {
    pub fn new(
        keyframes: Vec<Keyframe<A>>,
        easing: impl Fn(f32) -> f32 + Send + Sync + 'static,
        lerp: impl Fn(f32, &A, &A) -> A + Send + Sync + 'static,
        modifier: impl Fn(V, &A) -> V + Send + Sync + 'static,
    ) -> Result<Self, TrackError> {
        let last = keyframes.last().ok_or(TrackError::Empty)?;
        let mut previous = last.ticks;
        let mut repeated = 0;
        for (index, frame) in keyframes.iter().enumerate() {
            if index > 0 && frame.ticks < previous {
                return Err(TrackError::Unordered);
            }
            // The codec seeds the repeat counter with the final keyframe's tick.
            if keyframes.len() > 1 && frame.ticks == previous {
                repeated += 1;
                if repeated > 2 {
                    return Err(TrackError::TooManyAtTick(frame.ticks));
                }
            } else {
                repeated = 0;
            }
            previous = frame.ticks;
        }
        Ok(Self {
            keyframes: keyframes.into(),
            easing: Arc::new(easing),
            lerp: Arc::new(lerp),
            modifier: Arc::new(modifier),
        })
    }
    pub fn keyframes(&self) -> &[Keyframe<A>] {
        &self.keyframes
    }
    pub fn validate_period(&self, period_ticks: i32) -> Result<(), TrackError> {
        if period_ticks <= 0 {
            return Err(TrackError::InvalidPeriod);
        }
        for frame in &*self.keyframes {
            if !(0..=period_ticks).contains(&frame.ticks) {
                return Err(TrackError::KeyframeOutsidePeriod(frame.ticks));
            }
        }
        Ok(())
    }
    pub fn bake_sampler(
        &self,
        period: Option<i32>,
    ) -> Result<AttributeTrackSampler<V, A>, TrackError> {
        if let Some(period) = period {
            self.validate_period(period)?;
        }
        let mut segments = Vec::new();
        let last = self.keyframes.len() - 1;
        let first_tick = self.keyframes[0].ticks;
        let last_tick = self.keyframes[last].ticks;
        if last == 0 {
            segments.push(Segment {
                from: 0,
                to: 0,
                start: 0,
                end: 0,
            });
        } else {
            if let Some(period) = period {
                segments.push(Segment {
                    from: last,
                    to: 0,
                    start: last_tick.wrapping_sub(period),
                    end: first_tick,
                });
            }
            segments.extend(
                self.keyframes
                    .windows(2)
                    .enumerate()
                    .map(|(from, pair)| Segment {
                        from,
                        to: from + 1,
                        start: pair[0].ticks,
                        end: pair[1].ticks,
                    }),
            );
            if let Some(period) = period {
                segments.push(Segment {
                    from: last,
                    to: 0,
                    start: last_tick,
                    end: first_tick.wrapping_add(period),
                });
            }
        }
        Ok(AttributeTrackSampler {
            keyframes: self.keyframes.clone(),
            segments: segments.into(),
            easing: self.easing.clone(),
            lerp: self.lerp.clone(),
            modifier: self.modifier.clone(),
            period,
            cached: None,
        })
    }
}
impl<V: Clone> AttributeTrack<V> {
    pub fn overriding(
        keyframes: Vec<Keyframe<V>>,
        lerp: impl Fn(f32, &V, &V) -> V + Send + Sync + 'static,
    ) -> Result<Self, TrackError> {
        Self::new(keyframes, |alpha| alpha, lerp, |_, value| value.clone())
    }
}

struct Segment {
    from: usize,
    to: usize,
    start: i32,
    end: i32,
}

pub struct AttributeTrackSampler<V, A = V> {
    keyframes: Arc<[Keyframe<A>]>,
    segments: Arc<[Segment]>,
    easing: Easing,
    lerp: Interpolation<A>,
    modifier: Modifier<V, A>,
    period: Option<i32>,
    cached: Option<(i32, A)>,
}
impl<V, A> AttributeTrackSampler<V, A> {
    pub fn copy(&self) -> Self {
        Self {
            keyframes: self.keyframes.clone(),
            segments: self.segments.clone(),
            easing: self.easing.clone(),
            lerp: self.lerp.clone(),
            modifier: self.modifier.clone(),
            period: self.period,
            cached: None,
        }
    }
}
impl<V, A: Clone> AttributeTrackSampler<V, A> {
    pub fn sample(&self, ticks: i64) -> A {
        let sample = self
            .period
            .map_or(ticks, |period| ticks.rem_euclid(i64::from(period)));
        let segment = self
            .segments
            .iter()
            .find(|segment| sample < i64::from(segment.end))
            .unwrap_or_else(|| &self.segments[self.segments.len() - 1]);
        let from = &self.keyframes[segment.from].value;
        let to = &self.keyframes[segment.to].value;
        if sample <= i64::from(segment.start) {
            return from.clone();
        }
        if sample >= i64::from(segment.end) {
            return to.clone();
        }
        let alpha = (sample - i64::from(segment.start)) as f32
            / segment.end.wrapping_sub(segment.start) as f32;
        (self.lerp)((self.easing)(alpha), from, to)
    }
    /// Reads the clock only when the caller's cache tick changes.
    pub fn apply_time_based(
        &mut self,
        base: V,
        cache_tick_id: i32,
        total_ticks: impl FnOnce() -> i64,
    ) -> V {
        if self
            .cached
            .as_ref()
            .is_none_or(|(tick_id, _)| *tick_id != cache_tick_id)
        {
            self.cached = Some((cache_tick_id, self.sample(total_ticks())));
        }
        let (_, argument) = self.cached.as_ref().expect("cache populated");
        (self.modifier)(base, argument)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeMarkerInfo {
    pub ticks: i32,
    pub show_in_commands: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockTimeMarker {
    pub clock: String,
    pub period: Option<i32>,
    pub info: TimeMarkerInfo,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineError {
    InvalidPeriod,
    DuplicateAttribute(String),
    DuplicateMarker(String),
    InvalidMarker(String),
    MissingAttribute(String),
    InvalidTrack(String, TrackError),
}
#[derive(Clone)]
pub struct Timeline<V, A = V> {
    clock: String,
    period: Option<i32>,
    tracks: BTreeMap<String, (bool, AttributeTrack<V, A>)>,
    markers: BTreeMap<String, TimeMarkerInfo>,
}
impl<V, A> Timeline<V, A> {
    pub fn new(clock: impl Into<String>, period: Option<i32>) -> Result<Self, TimelineError> {
        if period.is_some_and(|ticks| ticks <= 0) {
            return Err(TimelineError::InvalidPeriod);
        }
        Ok(Self {
            clock: clock.into(),
            period,
            tracks: BTreeMap::new(),
            markers: BTreeMap::new(),
        })
    }
    pub fn clock(&self) -> &str {
        &self.clock
    }
    pub fn period_ticks(&self) -> Option<i32> {
        self.period
    }
    pub fn total_ticks(&self, read_clock: impl FnOnce(&str) -> i64) -> i64 {
        read_clock(&self.clock)
    }
    pub fn current_ticks(&self, total_ticks: i64) -> i64 {
        self.period
            .map_or(total_ticks, |period| total_ticks % i64::from(period))
    }
    pub fn period_count(&self, total_ticks: i64) -> i32 {
        self.period
            .map_or(0, |period| (total_ticks / i64::from(period)) as i32)
    }
    pub fn add_track(
        &mut self,
        id: String,
        syncable: bool,
        track: AttributeTrack<V, A>,
    ) -> Result<(), TimelineError> {
        if let Some(period) = self.period {
            track
                .validate_period(period)
                .map_err(|error| TimelineError::InvalidTrack(id.clone(), error))?;
        }
        match self.tracks.entry(id) {
            Entry::Vacant(entry) => {
                entry.insert((syncable, track));
                Ok(())
            }
            Entry::Occupied(entry) => Err(TimelineError::DuplicateAttribute(entry.key().clone())),
        }
    }
    pub fn add_time_marker(
        &mut self,
        id: String,
        info: TimeMarkerInfo,
    ) -> Result<(), TimelineError> {
        if info.ticks < 0 || self.period.is_some_and(|period| info.ticks >= period) {
            return Err(TimelineError::InvalidMarker(id));
        }
        match self.markers.entry(id) {
            Entry::Vacant(entry) => {
                entry.insert(info);
                Ok(())
            }
            Entry::Occupied(entry) => Err(TimelineError::DuplicateMarker(entry.key().clone())),
        }
    }
    pub fn attributes(&self) -> impl Iterator<Item = &str> {
        self.tracks.keys().map(String::as_str)
    }
    pub fn create_track_sampler(
        &self,
        attribute: &str,
    ) -> Result<AttributeTrackSampler<V, A>, TimelineError> {
        let (_, track) = self
            .tracks
            .get(attribute)
            .ok_or_else(|| TimelineError::MissingAttribute(attribute.to_owned()))?;
        track
            .bake_sampler(self.period)
            .map_err(|error| TimelineError::InvalidTrack(attribute.to_owned(), error))
    }
    pub fn register_time_markers(&self, mut output: impl FnMut(&str, ClockTimeMarker)) {
        for (id, &info) in &self.markers {
            output(
                id,
                ClockTimeMarker {
                    clock: self.clock.clone(),
                    period: self.period,
                    info,
                },
            );
        }
    }
    pub fn validate_registry<'a>(
        timelines: impl IntoIterator<Item = (&'a str, &'a Self)>,
    ) -> BTreeMap<&'a str, TimelineError>
    where
        V: 'a,
        A: 'a,
    {
        let mut seen = BTreeSet::new();
        let mut errors = BTreeMap::new();
        for (id, timeline) in timelines {
            for marker in timeline.markers.keys() {
                if !seen.insert((&timeline.clock, marker)) {
                    errors.insert(id, TimelineError::DuplicateMarker(marker.clone()));
                }
            }
        }
        errors
    }
}
impl<V: Clone, A: Clone> Timeline<V, A> {
    pub fn network_view(&self) -> Self {
        let mut result = self.clone();
        result.tracks.retain(|_, (syncable, _)| *syncable);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_timeline_wrap_cache_and_marker_rules() {
        assert!(matches!(
            Timeline::<f32>::new("clock", Some(0)),
            Err(TimelineError::InvalidPeriod)
        ));
        let mut timeline = Timeline::new("clock", Some(12)).unwrap();
        let track = AttributeTrack::new(
            vec![
                Keyframe {
                    ticks: 2,
                    value: 0.0f32,
                },
                Keyframe {
                    ticks: 6,
                    value: 8.0,
                },
            ],
            |alpha| alpha,
            |alpha, &from, &to| from + alpha * (to - from),
            |base, &value| base + value,
        )
        .unwrap();
        assert!(matches!(
            track.bake_sampler(Some(0)),
            Err(TrackError::InvalidPeriod)
        ));
        timeline.add_track("value".into(), true, track).unwrap();
        let mut sampler = timeline.create_track_sampler("value").unwrap();
        assert_eq!(sampler.sample(4), 4.0);
        assert_eq!(sampler.sample(10), 4.0);
        assert_eq!(sampler.sample(-2), 4.0);
        assert_eq!(timeline.current_ticks(-2), -2);
        assert_eq!(timeline.period_count(-13), -1);
        assert_eq!(sampler.apply_time_based(12.0, 0, || 6), 20.0);
        assert_eq!(sampler.apply_time_based(11.0, 0, || panic!("cached")), 19.0);
        assert_eq!(sampler.copy().apply_time_based(11.0, 0, || 2), 11.0);
        assert!(
            timeline
                .add_time_marker(
                    "invalid".into(),
                    TimeMarkerInfo {
                        ticks: 12,
                        show_in_commands: false
                    }
                )
                .is_err()
        );
    }
    #[test]
    fn canvas_keyframe_discontinuity_is_right_continuous() {
        let track = AttributeTrack::overriding(
            [(0, 0.0), (5, 5.0), (5, 20.0), (10, 30.0)]
                .into_iter()
                .map(|(ticks, value)| Keyframe { ticks, value })
                .collect(),
            |alpha, from, to| from + alpha * (to - from),
        )
        .unwrap();
        let sampler = track.bake_sampler(None).unwrap();
        assert_eq!(sampler.sample(4), 4.0);
        assert_eq!(sampler.sample(5), 20.0);
        assert_eq!(sampler.sample(6), 22.0);
    }
    #[test]
    fn canvas_terminal_duplicate_uses_first_value_on_the_boundary() {
        let track = AttributeTrack::overriding(
            [(0, 0), (5, 3), (5, 7)]
                .into_iter()
                .map(|(ticks, value)| Keyframe { ticks, value })
                .collect(),
            |_, &from, _| from,
        )
        .unwrap();
        let sampler = track.bake_sampler(None).unwrap();
        assert_eq!(sampler.sample(5), 3);
        assert_eq!(sampler.sample(6), 7);
    }
}
