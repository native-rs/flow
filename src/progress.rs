//! The horizontal axis is copied bytes, not elapsed time. The end of the trace,
//! the progress underline, and the reported percentage all share one fraction.
use crate::compact::{plural, size};

const HISTORY: usize = 180;

pub fn record(samples: &mut Vec<[u64; 2]>, bytes: u64, speed: u64) {
    if samples.last().is_some_and(|p| p[0] > bytes) {
        samples.clear();
    }
    if let Some(last) = samples.last_mut().filter(|p| p[0] == bytes) {
        last[1] = speed;
        return;
    }
    if samples.len() == HISTORY {
        // Retain both ends when downsampling. Don't scroll old points onto new byte offsets.
        let mut i = 0;
        samples.retain(|_| {
            i += 1;
            i % 2 == 1 || i == HISTORY
        });
    }
    samples.push([bytes, speed]);
}

pub fn fraction(bytes: u64, total: u64) -> f32 {
    if total == 0 {
        0.
    } else {
        (bytes as f64 / total as f64).min(1.) as f32
    }
}

/// Returns normalised (x, y), y grows down. No invented measurements.
pub fn trace(samples: &[[u64; 2]], total: u64) -> Vec<(f32, f32)> {
    if total == 0 || samples.is_empty() {
        return Vec::new();
    }
    let peak = samples.iter().map(|p| p[1]).max().unwrap_or(0).max(1) as f32;
    let mut points = Vec::with_capacity(samples.len() + 1);
    points.push((0., 0.98));
    points.extend(
        samples
            .iter()
            .map(|p| (fraction(p[0], total), 0.98 - 0.78 * p[1] as f32 / peak)),
    );
    points
}

pub fn remaining(files: u64, bytes: u64, speed: u64) -> String {
    let count = if files == 0 {
        String::new()
    } else {
        let verb = if files % 10 == 1 && files % 100 != 11 {
            "Остался"
        } else {
            "Осталось"
        };
        format!(
            "{verb} {files} {}",
            plural(files, ["файл", "файла", "файлов"])
        )
    };
    let time = if speed > 0 && bytes > 0 && (5..60).contains(&bytes.div_ceil(speed)) {
        Some(format!("около {} с", bytes.div_ceil(speed)))
    } else {
        crate::compact::time_left(bytes, speed)
    };
    match (count.is_empty(), time) {
        (false, Some(t)) => format!("{count} · {t}"),
        (true, Some(t)) => format!("Осталось {t}"),
        (true, None) if bytes > 0 => format!("Осталось {}", size(bytes)),
        _ => count,
    }
}
pub fn volume(bytes: u64, total: u64) -> String {
    if total == 0 {
        return size(bytes);
    }
    let (a, b) = (size(bytes), size(total));
    if let (Some((short, u)), Some((_, v))) = (a.rsplit_once(' '), b.rsplit_once(' '))
        && u == v
    {
        return format!("{short} из {b}");
    }
    format!("{a} из {b}")
}
pub fn title(state: &str, moving: bool, bytes: u64, total: u64, files: u64) -> String {
    let verb = if moving {
        "Перенесено"
    } else {
        "Скопировано"
    };
    let percent = if total > 0 {
        format!("{:.0} %", (fraction(bytes, total) * 100.).round().min(99.))
    } else {
        String::new()
    };
    match state {
        "done" if files > 0 => format!(
            "{verb} {files} {}",
            plural(files, ["файл", "файла", "файлов"])
        ),
        "done" => verb.to_owned(),
        "running" if total > 0 => format!("{verb} {percent}"),
        "running" if moving => "Перенос".into(),
        "running" => "Копирование".into(),
        "paused" if total > 0 => format!("Приостановлено · {percent}"),
        "paused" => "Приостановлено".into(),
        "queued" => "В очереди".into(),
        "scanning" => "Подготовка".into(),
        "verifying" => "Проверка копии".into(),
        "finishing" => "Завершение".into(),
        "confirm" => "Подтвердите перенос".into(),
        "conflict" => "Имя уже занято".into(),
        "cancelled" => "Отменено".into(),
        _ => "Требуется проверка".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn after_many_updates_the_graph_still_starts_at_zero_and_ends_at_progress() {
        let mut v = vec![];
        for i in 1..=6800 {
            record(&mut v, i, 120 + i % 20);
        }
        let points = trace(&v, 10000);
        assert!(v.len() <= HISTORY);
        assert_eq!(points[0].0, 0.);
        assert_eq!(points.last().unwrap().0, 0.68);
        assert!(points.windows(2).all(|p| p[0].0 <= p[1].0));
        assert!(points.iter().all(|p| p.1 >= 0. && p.1 <= 1.));
    }
    #[test]
    fn paused_and_recovered_jobs_do_not_add_fake_progress() {
        let mut v = vec![[100, 12]];
        record(&mut v, 100, 0);
        assert_eq!(v, [[100, 0]]);
        record(&mut v, 12, 43);
        assert_eq!(v, [[12, 43]]);
        assert!(trace(&v, 0).is_empty());
        assert_eq!(fraction(120, 100), 1.);
        assert_eq!(fraction(0, 0), 0.);
    }
    #[test]
    fn reference_numbers() {
        assert_eq!(
            volume(8_400 * 1024 * 1024, 12_400 * 1024 * 1024),
            "8,2 из 12,1 ГБ"
        );
        assert_eq!(volume(1024, 1024 * 1024), "1,0 КБ из 1,0 МБ");
        assert_eq!(remaining(41, 42, 1), "Остался 41 файл · около 42 с");
        assert_eq!(remaining(14, 42, 0), "Осталось 14 файлов");
        assert_eq!(title("running", false, 84, 124, 128), "Скопировано 68 %");
        assert_eq!(
            title("paused", false, 84, 124, 128),
            "Приостановлено · 68 %"
        );
        assert_eq!(title("running", true, 100, 100, 1), "Перенесено 99 %");
        assert_eq!(title("done", true, 100, 100, 1), "Перенесено 1 файл");
    }
}
