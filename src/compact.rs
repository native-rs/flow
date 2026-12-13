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
pub fn curve(samples: &[u64], width: f32, height: f32) -> Vec<(f32, f32)> {
    if samples.len() < 2 {
        return vec![(0., height / 2.), (width, height / 2.)];
    }
    let smooth: Vec<f32> = (0..samples.len())
        .map(|i| {
            let near = &samples[i.saturating_sub(2)..(i + 3).min(samples.len())];
            near.iter().sum::<u64>() as f32 / near.len() as f32
        })
        .collect();
    let peak = smooth.iter().copied().fold(1., f32::max);
    let step = width / (smooth.len() - 1) as f32;
    smooth
        .iter()
        .enumerate()
        // The peak stays a fifth below the top edge, an idle copy two pixels above the bottom.
        .map(|(i, v)| {
            (
                i as f32 * step,
                height - 2. - v / peak * (height * 0.8 - 2.),
            )
        })
        .collect()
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
        assert_eq!(curve(&[], 100., 50.), [(0., 25.), (100., 25.)]);
        let points = curve(&[0, 10, 0, 10, 0, 10, 40], 120., 50.);
        assert_eq!(points.len(), 7);
        assert_eq!((points[0].0, points[6].0), (0., 120.));
        assert!(points.iter().all(|(_, y)| (10. ..=48.).contains(y)));
        // Neighbouring samples are averaged: the saw 0, 10, 0, 10 does not reach the bottom.
        assert!(points[2].1 < 48.);
    }
}
