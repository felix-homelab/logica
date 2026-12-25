//! Grouping channels into buses (`docs/architecture.md`): channels busy at the same moments, or whose edges line
//! up with a clock, belong together. Behaviour follows Signal Detective (decision D12).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use logica_core::Level;
use logica_core::measure::{
    ChannelMeasurement, Periodicity, Span, measure_duty_level, measure_periodicity, total_length,
};

use crate::window::{WinChannel, Window};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Bus {
    pub id: String,
    /// Physical channel numbers, ascending.
    pub channels: Vec<u32>,
    /// Why the channels were put together (or left alone), in plain words.
    pub reason: String,
}

pub(crate) fn bus_id(channels: &[u32]) -> String {
    format!("bus-{}", channels.iter().map(u32::to_string).collect::<Vec<_>>().join("-"))
}

/// Fraction of `a`'s spans that overlap any of `b`'s.
fn overlap_share(a: &[Span], b: &[Span], pad: f64) -> f64 {
    if a.is_empty() {
        return 0.0;
    }
    let mut hit = 0;
    let mut j = 0;
    for x in a {
        while j < b.len() && b[j].end + pad < x.start {
            j += 1;
        }
        if b.get(j).is_some_and(|y| y.start - pad <= x.end) {
            hit += 1;
        }
    }
    f64::from(hit) / a.len() as f64
}

/// Fraction of `b`'s edges that land within `w` samples of an edge of `a`.
fn edge_sync(a: &[u64], b: &[u64], w: u64) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    // both lists ascend, so the first edge of `a` not before `s - w` only moves forward
    let mut k = 0;
    let hit = b
        .iter()
        .filter(|&&s| {
            while a.get(k).is_some_and(|&x| x < s.saturating_sub(w)) {
                k += 1;
            }
            a.get(k).is_some_and(|&x| x <= s + w)
        })
        .count();
    hit as f64 / b.len() as f64
}

/// How likely chance may be to explain that a line is quiet before it no longer counts as chance.
const CHANCE: f64 = 0.01;
/// The same for a line that repeats evenly. Its frames are one observation and not many: another
/// line run by the same timer meets it at the same place every time. This is the limit for putting
/// two lines together.
const CHANCE_EVEN: f64 = 0.05;
/// The limit for lines already known to belong together, or when nothing else explains the clock.
pub(crate) const CHANCE_EVEN_LOOSE: f64 = 0.5;

/// How `other` keeps quiet in the stretches where `line` is at `level`: the share of them without
/// an edge, the share chance would give, and how many there are. For chance, each stretch is put
/// anywhere between the first and last edge of `line`. Edges within `tol` samples of an edge of
/// `line` belong to that edge. `None` when more than one stretch in ten has an edge.
fn quiet_share(line: &WinChannel, level: Level, other: &WinChannel, tol: u64) -> Option<(f64, f64, f64)> {
    let (&first, &last) = (line.edges.first()?, line.edges.last()?);
    let mut lengths: Vec<u64> = Vec::new();
    let mut misses = 0;
    for (i, w) in line.edges.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        if line.pulse_level(i) != level || b - a <= 2 * tol {
            continue;
        }
        let next = other.edges.partition_point(|&e| e <= a + tol);
        let from = next.checked_sub(1).map_or(a, |k| other.edges[k].max(a));
        let to = other.edges.get(next).map_or(b, |&e| e.min(b));
        lengths.push(to - from);
        if to < b - tol {
            misses += 1;
            // most lines fail here at once, however many edges they have
            if misses > 8 && misses * 10 > lengths.len() {
                return None;
            }
        }
    }
    if lengths.is_empty() || misses * 10 > lengths.len() {
        return None;
    }

    // the share of places where a stretch of each length meets no edge
    let shortest = lengths.iter().copied().min().unwrap_or(0);
    let mut gaps: Vec<u64> = Vec::new();
    let mut before = first;
    for e in other.edges.iter().copied().filter(|&e| e > first && e < last).chain([last]) {
        if e - before > shortest {
            gaps.push(e - before);
        }
        before = e;
    }
    gaps.sort_unstable();
    // room[i]: the summed length of the gaps from the i-th on
    let mut room = vec![0u64; gaps.len() + 1];
    for i in (0..gaps.len()).rev() {
        room[i] = room[i + 1] + gaps[i];
    }
    let n = lengths.len() as f64;
    let places = |&d: &u64| {
        let i = gaps.partition_point(|&g| g <= d);
        (room[i] - d * (gaps.len() - i) as u64) as f64 / (last - first).saturating_sub(d).max(1) as f64
    };
    let expected = (lengths.iter().map(places).sum::<f64>() / n).clamp(1e-9, 1.0);
    Some((1.0 - misses as f64 / n, expected, n))
}

/// Whether `other` keeps quiet while `line` is at `level`, more often than chance would have it.
pub(crate) fn quiet_while(line: &WinChannel, level: Level, other: &WinChannel, tol: u64) -> bool {
    let Some((seen, expected, n)) = quiet_share(line, level, other, tol) else { return false };
    // Hoeffding's bound on meeting so few edges by chance
    let part = |x: f64, y: f64| if x > 0.0 { x * (x / y).ln() } else { 0.0 };
    seen > expected && (-n * (part(seen, expected) + part(1.0 - seen, 1.0 - expected))).exp() < CHANCE
}

/// The rest level of `line` if it frames the pulses of `clk` the way a chip select does: the clock
/// stands still in the stretches at that level and runs in nearly every one away from it.
fn select_rest(line: &WinChannel, clk: &WinChannel, tol: u64, even_chance: f64) -> Option<Level> {
    let runs_away_from = |rest: Level| {
        let (mut stretches, mut idle) = (0, 0);
        for (_, w) in line.edges.windows(2).enumerate().filter(|&(i, _)| line.pulse_level(i) != rest) {
            stretches += 1;
            let next = clk.edges.partition_point(|&e| e < w[0]);
            idle += usize::from(clk.edges.get(next).is_none_or(|&e| e > w[1]));
        }
        stretches > 0 && idle * 10 <= stretches
    };
    // the quiet stretches first: nearly every pair of busy lines fails there after a few
    let rest = [Level::High, Level::Low]
        .into_iter()
        .find(|&rest| quiet_while(line, rest, clk, tol) && runs_away_from(rest))?;
    let even = measure_periodicity(&line.edges, line.initial, 1).is_some()
        || measure_duty_level(&line.edges, line.initial, 1).is_some();
    let once = || quiet_share(line, rest, clk, tol).is_some_and(|(_, expected, _)| expected < even_chance);
    (!even || once()).then_some(rest)
}

/// How far a line may move from the chip select's edges and still belong to them: half a clock
/// period.
pub(crate) fn tolerance(p: &Periodicity) -> u64 {
    crate::num::to_u64((p.period_samples / 2.0).ceil()).max(1)
}

/// How long `line` is away from `rest`.
fn held(line: &WinChannel, rest: Level) -> u64 {
    let away = |&(i, _): &(usize, &[u64])| line.pulse_level(i) != rest;
    line.edges.windows(2).enumerate().filter(away).map(|(_, w)| w[1] - w[0]).sum()
}

/// The line that frames the pulses of `clk` like a chip select, and its rest level. Of several the
/// one that holds them most closely: a PWM run by the same timer can enclose every burst as well,
/// and so can the chip select of another bus.
pub(crate) fn select_of<'a>(
    clk: &WinChannel,
    lines: impl Iterator<Item = &'a WinChannel>,
    tol: u64,
    even_chance: f64,
) -> Option<(&'a WinChannel, Level)> {
    lines
        .filter(|c| c.index != clk.index)
        .filter_map(|c| select_rest(c, clk, tol, even_chance).map(|rest| (c, rest)))
        .min_by_key(|&(c, rest)| held(c, rest))
}

/// Puts channels that belong together into one bus. Three tests, any of them links a pair:
/// one channel frames the bursts of a regular clock like a chip select, or changes only inside the
/// frames of one (this works however short or even the pauses are); most bursts of one channel
/// overlap bursts of the other (channels busy nearly all the time are left out of this test, as
/// they overlap everything by chance); or one channel is a regular clock and most edges of the
/// other line up with its edges, clearly more often than chance.
pub fn group_buses(window: &Window, m: &BTreeMap<u32, ChannelMeasurement>) -> Vec<Bus> {
    let samples = window.samples().max(1) as f64;
    let active: Vec<&WinChannel> = window.channels.iter().filter(|c| !c.edges.is_empty()).collect();
    let mut parent: BTreeMap<u32, u32> = active.iter().map(|c| (c.index, c.index)).collect();
    fn find(parent: &mut BTreeMap<u32, u32>, x: u32) -> u32 {
        let mut r = x;
        while parent[&r] != r {
            r = parent[&r];
        }
        parent.insert(x, r);
        r
    }
    let mut why: BTreeMap<(u32, u32), String> = BTreeMap::new();
    let mut link = |parent: &mut BTreeMap<u32, u32>, a: u32, b: u32, reason: String| {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent.insert(rb, ra);
        }
        why.insert((a.min(b), a.max(b)), reason);
    };

    // clocks with their chip select, its rest level and the tolerance
    let mut framed: Vec<(&WinChannel, &WinChannel, Level, u64)> = Vec::new();
    for &clk in &active {
        // a clock that never pauses has nothing to frame
        let Some(p) = m[&clk.index].periodic.as_ref().filter(|p| p.pulses_per_burst.len() > 1) else {
            continue;
        };
        let tol = tolerance(p);
        if let Some((cs, rest)) = select_of(clk, active.iter().copied(), tol, CHANCE_EVEN) {
            let why = format!(
                "channel {} frames the clock bursts on channel {} like a chip select",
                cs.index, clk.index
            );
            link(&mut parent, clk.index, cs.index, why);
            framed.push((clk, cs, rest, tol));
        }
    }
    let selects: Vec<u32> = framed.iter().map(|f| f.1.index).collect();
    let mut placed: Vec<u32> = framed.iter().flat_map(|f| [f.0.index, f.1.index]).collect();
    for &data in &active {
        if placed.contains(&data.index) {
            continue;
        }
        let inside = framed.iter().filter(|&&(_, cs, rest, tol)| quiet_while(cs, rest, data, tol));
        if let Some((_, cs, ..)) = inside.min_by_key(|f| held(f.1, f.2)) {
            let why =
                format!("channel {} changes only inside the frames of channel {}", data.index, cs.index);
            link(&mut parent, cs.index, data.index, why);
            placed.push(data.index);
        }
    }

    for i in 0..active.len() {
        for j in i + 1..active.len() {
            let (a, b) = (active[i], active[j]);
            // both have found their chip select: being busy together says no more about them
            if placed.contains(&a.index) && placed.contains(&b.index) {
                continue;
            }
            let (ma, mb) = (&m[&a.index], &m[&b.index]);
            let busy_a = total_length(&ma.bursts) / samples;
            let busy_b = total_length(&mb.bursts) / samples;
            if busy_a < 0.6 && busy_b < 0.6 {
                let pad =
                    ma.narrowest.map_or(1.0, |n| n.samples).max(mb.narrowest.map_or(1.0, |n| n.samples));
                let ab = overlap_share(&ma.bursts, &mb.bursts, pad);
                let ba = overlap_share(&mb.bursts, &ma.bursts, pad);
                if ab.max(ba) >= 0.8 && ab.min(ba) >= 0.2 {
                    link(
                        &mut parent,
                        a.index,
                        b.index,
                        format!("channels {} and {} are busy at the same moments", a.index, b.index),
                    );
                    continue;
                }
            }
            for (clk, other, mc, mo) in [(a, b, ma, mb), (b, a, mb, ma)] {
                let Some(p) = &mc.periodic else { continue };
                if selects.contains(&other.index)
                    || other.edges.len() < 8
                    || mo.periodic.as_ref().is_some_and(|q| q.period_samples == p.period_samples)
                {
                    continue;
                }
                let w = (0.05 * p.period_samples)
                    .min(0.1 * mo.narrowest.map_or(10.0, |n| n.samples))
                    .round()
                    .max(1.0);
                let sync = edge_sync(&clk.edges, &other.edges, crate::num::to_u64(w));
                let chance = (clk.edges.len() as f64 / samples * (2.0 * w + 1.0)).min(1.0);
                if sync >= 0.8 && sync - chance >= 0.3 {
                    link(
                        &mut parent,
                        clk.index,
                        other.index,
                        format!(
                            "the edges of channel {} line up with the clock on channel {}",
                            other.index, clk.index
                        ),
                    );
                    break;
                }
            }
        }
    }

    let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for c in &active {
        let r = find(&mut parent, c.index);
        groups.entry(r).or_default().push(c.index);
    }
    let mut buses: Vec<Bus> = Vec::new();
    for mut list in groups.into_values() {
        list.sort_unstable();
        let reason = if list.len() == 1 {
            format!(
                "channel {} is not busy at the same moments as any other channel, so it is on its own",
                list[0]
            )
        } else {
            why.iter()
                .filter(|((a, _), _)| list.contains(a))
                .map(|(_, v)| v.clone())
                .take(3)
                .collect::<Vec<_>>()
                .join("; ")
        };
        buses.push(Bus { id: bus_id(&list), channels: list, reason });
    }
    // Channels that never change get a bus of their own so they still appear in the results.
    for c in &window.channels {
        if c.edges.is_empty() {
            buses.push(Bus {
                id: format!("bus-{}", c.index),
                channels: vec![c.index],
                reason: format!("channel {} never changes level", c.index),
            });
        }
    }
    buses.sort_by_key(|b| b.channels[0]);
    buses
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest_of(line: &WinChannel, clk: &WinChannel, tol: u64) -> Option<Level> {
        select_rest(line, clk, tol, CHANCE_EVEN)
    }

    fn line(index: u32, initial: Level, edges: Vec<u64>) -> WinChannel {
        WinChannel { index, slot: index as usize, name: String::new(), initial, edges }
    }

    /// 16 clock pulses of 20 samples for every start.
    fn clock(starts: &[u64]) -> WinChannel {
        line(0, Level::Low, starts.iter().flat_map(|s| (0..32).map(move |i| s + 10 * i)).collect())
    }

    fn frames(n: u64, period: u64) -> Vec<u64> {
        (0..n).map(|k| 1000 + k * period).collect()
    }

    #[test]
    fn a_line_low_around_every_clock_burst_rests_high() {
        let starts = frames(8, 700);
        let cs = |lead: u64| starts.iter().flat_map(|s| [s - lead, s + 310 + lead]).collect::<Vec<_>>();
        let clk = clock(&starts);
        assert_eq!(rest_of(&line(1, Level::High, cs(20)), &clk, 10), Some(Level::High));
        assert_eq!(rest_of(&line(1, Level::Low, cs(20)), &clk, 10), Some(Level::Low));
        // on the very samples of the first and last clock edge
        assert_eq!(rest_of(&line(1, Level::High, cs(0)), &clk, 10), Some(Level::High));
        // the window begins inside a frame
        assert_eq!(rest_of(&line(1, Level::Low, cs(20)[1..].to_vec()), &clk, 10), Some(Level::High));
        // a constant line and one with a single edge frame nothing
        assert_eq!(rest_of(&line(1, Level::High, vec![]), &clk, 10), None);
        assert_eq!(rest_of(&line(1, Level::High, vec![900]), &clk, 10), None);
    }

    #[test]
    fn one_missed_frame_in_ten_is_a_glitch_and_more_are_not() {
        let starts = frames(41, 700);
        let edges: Vec<u64> = starts.iter().flat_map(|s| [s - 10, s + 320]).collect();
        let disturbed = |every: usize| {
            let mut e = clock(&starts).edges;
            // a stray clock pulse in every n-th pause
            for s in starts.iter().step_by(every) {
                e.extend([s + 500, s + 502]);
            }
            e.sort_unstable();
            line(0, Level::Low, e)
        };
        let cs = line(1, Level::High, edges);
        assert_eq!(rest_of(&cs, &disturbed(14), 10), Some(Level::High));
        assert_eq!(rest_of(&cs, &disturbed(5), 10), None);
    }

    #[test]
    fn a_pwm_on_the_same_timer_is_no_chip_select() {
        // every burst falls into the same place of the PWM: that is seen once, not 40 times
        let starts = frames(40, 1300);
        let clk = clock(&starts);
        let line = |lead: u64, trail: u64| {
            line(1, Level::High, starts.iter().flat_map(|s| [s - lead, s + 310 + trail]).collect())
        };
        assert_eq!(rest_of(&line(20, 130), &clk, 10), None);
        assert_eq!(select_rest(&line(20, 130), &clk, 10, CHANCE_EVEN_LOOSE), Some(Level::High));
        assert_eq!(rest_of(&line(20, 20), &clk, 10), Some(Level::High));
        // of two lines around the same bursts the closer one is the chip select
        let mut far = line(25, 25);
        far.index = 2;
        let near = line(20, 20);
        for lines in [[&far, &near], [&near, &far]] {
            assert_eq!(select_of(&clk, lines.into_iter(), 10, CHANCE_EVEN).map(|(c, _)| c.index), Some(1));
        }
    }

    #[test]
    fn quiet_by_chance_is_no_evidence() {
        // short pulses in long pauses: nearly any place would have been quiet
        let starts = frames(8, 100_000);
        let clk = clock(&starts);
        let pulses: Vec<u64> = starts.iter().flat_map(|s| [s + 50_000, s + 50_100]).collect();
        assert_eq!(rest_of(&line(1, Level::High, pulses), &clk, 10), None);
        // a data line that changes once
        let cs = line(1, Level::High, starts.iter().flat_map(|s| [s - 20, s + 330]).collect());
        assert!(!quiet_while(&cs, Level::High, &line(2, Level::Low, vec![1100]), 10));
        assert!(quiet_while(&cs, Level::High, &clk, 10));
        // pauses shorter than the tolerance say nothing
        assert!(!quiet_while(&cs, Level::High, &clk, 100_000));
    }
}
