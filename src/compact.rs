//! Wording and numbers of the compact transfer view.

/// Size with a decimal comma and binary steps, the way Windows shows it: `1,4 ГБ`.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024. && unit < UNITS.len() - 1 {
        value /= 1024.;
        unit += 1;
    }
    if unit == 0 || value >= 100. {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

/// Russian plural: `plural(21, ["файл", "файла", "файлов"])`.
pub fn plural(n: u64, forms: [&'static str; 3]) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=14) => forms[2],
        (1, _) => forms[0],
        (2..=4, _) => forms[1],
        _ => forms[2],
    }
}

/// Rough time left, rounded up so it does not promise less than it takes.
pub fn time_left(bytes_left: u64, speed: u64) -> Option<String> {
    if speed == 0 || bytes_left == 0 {
        return None;
    }
    let seconds = bytes_left.div_ceil(speed);
    Some(match seconds {
        0..=4 => "несколько секунд".into(),
        5..=59 => format!("около {} с", seconds.div_ceil(5) * 5),
        60..=3599 => format!("около {} мин", seconds.div_ceil(60)),
        _ => {
            let hours = seconds / 3600;
            let minutes = (seconds % 3600).div_ceil(60);
            if minutes == 0 || minutes == 60 {
                format!("около {} ч", hours + minutes / 60)
            } else {
                format!("около {hours} ч {minutes} мин")
            }
        }
    })
}

/// "Осталось 96 файлов · 1,2 ГБ · около 2 мин".
pub fn left(files_left: u64, bytes_left: u64, speed: u64) -> String {
    let mut parts = vec![];
    if files_left > 0 {
        let word = plural(files_left, ["файл", "файла", "файлов"]);
        parts.push(format!("{files_left} {word}"));
    }
    parts.push(size(bytes_left));
    parts.extend(time_left(bytes_left, speed));
    let verb = if files_left % 10 == 1 && files_left % 100 != 11 {
        "Остался"
    } else {
        "Осталось"
    };
    format!("{verb} {}", parts.join(" · "))
}

/// Keeps the last `keep` speed samples for the graph.
pub fn push_sample(samples: &mut Vec<u64>, speed: u64, keep: usize) {
    samples.push(speed);
    if samples.len() > keep {
        samples.drain(..samples.len() - keep);
    }
}

/// Points of the speed curve inside a `width` × `height` box, left to right, y growing down.
/// Samples are averaged with their neighbours so a throttled copy does not draw a saw.
///
/// `slide` runs from 0 to 1 while the newest sample moves into place: at 0 the curve is the
/// one drawn before that sample arrived, at 1 the sample is fully shown. With `full` the
/// oldest sample leaves through the left edge instead of the curve being squeezed.
pub fn curve(samples: &[u64], slide: f32, full: bool, width: f32, height: f32) -> Vec<(f32, f32)> {
    let n = samples.len();
    if n < 2 {
        return vec![(0., height / 2.), (width, height / 2.)];
    }
    let slide = slide.clamp(0., 1.);
    let smooth: Vec<f32> = (0..n)
        .map(|i| {
            let near = &samples[i.saturating_sub(2)..(i + 3).min(n)];
            near.iter().sum::<u64>() as f32 / near.len() as f32
        })
        .collect();
    let mix = |from: f32, to: f32| from + (to - from) * slide;
    let peak = mix(
        smooth[..n - 1].iter().copied().fold(1., f32::max),
        smooth.iter().copied().fold(1., f32::max),
    );
    // The peak stays a fifth below the top edge, an idle copy two pixels above the bottom.
    let y = |v: f32| height - 2. - (v / peak).min(1.) * (height * 0.8 - 2.);
    let (step, shift) = if full {
        (width / (n - 2).max(1) as f32, slide)
    } else {
        (width / (n as f32 - 2. + slide).max(0.001), 0.)
    };
    let mut points: Vec<(f32, f32)> = smooth[..n - 1]
        .iter()
        .enumerate()
        .map(|(i, v)| (((i as f32 - shift) * step).min(width), y(*v)))
        .collect();
    points.push((width, y(mix(smooth[n - 2], smooth[n - 1]))));
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_one_notation() {
        assert_eq!(size(0), "0 Б");
        assert_eq!(size(1023), "1023 Б");
        assert_eq!(size(1536), "1,5 КБ");
        assert_eq!(size(30 * 1024 * 1024), "30,0 МБ");
        assert_eq!(size(1_288_490_189), "1,2 ГБ");
        assert_eq!(size(150 * 1024 * 1024), "150 МБ");
    }

    #[test]
    fn what_is_left_reads_as_a_sentence() {
        assert_eq!(
            left(96, 1_288_490_189, 10 * 1024 * 1024),
            "Осталось 96 файлов · 1,2 ГБ · около 3 мин"
        );
        assert_eq!(left(1, 2048, 0), "Остался 1 файл · 2,0 КБ");
        assert_eq!(
            left(22, 2048, 1024),
            "Осталось 22 файла · 2,0 КБ · несколько секунд"
        );
        assert_eq!(left(0, 2048, 0), "Осталось 2,0 КБ");
        assert_eq!(left(11, 1, 0), "Осталось 11 файлов · 1 Б");
    }

    #[test]
    fn time_is_rounded_up() {
        assert_eq!(time_left(100, 0), None);
        assert_eq!(time_left(0, 5), None);
        assert_eq!(time_left(12, 1).unwrap(), "около 15 с");
        assert_eq!(time_left(61, 1).unwrap(), "около 2 мин");
        assert_eq!(time_left(3600, 1).unwrap(), "около 1 ч");
        assert_eq!(time_left(3600 + 59 * 60 + 1, 1).unwrap(), "около 2 ч");
        assert_eq!(time_left(2 * 3600 + 600, 1).unwrap(), "около 2 ч 10 мин");
    }

    #[test]
    fn the_graph_keeps_recent_samples() {
        let mut samples = vec![];
        for speed in 0..10 {
            push_sample(&mut samples, speed, 4);
        }
        assert_eq!(samples, [6, 7, 8, 9]);
    }

    #[test]
    fn the_curve_spans_the_box_and_stays_inside() {
        assert_eq!(curve(&[], 1., false, 100., 50.), [(0., 25.), (100., 25.)]);
        let points = curve(&[0, 10, 0, 10, 0, 10, 40], 1., false, 120., 50.);
        assert_eq!(points.len(), 7);
        assert_eq!((points[0].0, points[5].0, points[6].0), (0., 100., 120.));
        assert!(points.iter().all(|(_, y)| (10. ..=48.).contains(y)));
        // Neighbouring samples are averaged: the saw 0, 10, 0, 10 does not reach the bottom.
        assert!(points[2].1 < 48.);
    }
    #[test]
    fn a_new_sample_slides_in_from_the_previous_point() {
        let samples = [10, 10, 10, 40];
        // Before the slide the newest point sits on the previous one: nothing jumps.
        let start = curve(&samples, 0., false, 90., 50.);
        assert_eq!(start[2], start[3]);
        assert_eq!((start[1].0, start[3].0), (45., 90.));
        let half = curve(&samples, 0.5, false, 90., 50.);
        assert_eq!((half[1].0, half[2].0, half[3].0), (36., 72., 90.));
        assert!(half[3].1 < half[2].1);
        // A full graph scrolls: the oldest point leaves to the left, the spacing stays.
        let scroll = curve(&samples, 0.5, true, 90., 50.);
        assert_eq!((scroll[0].0, scroll[1].0, scroll[3].0), (-22.5, 22.5, 90.));
        assert_eq!(curve(&samples, 1., true, 90., 50.)[2].0, 45.);
    }
}
