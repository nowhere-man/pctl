use std::{
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

// Each worker takes the next free slot. Restore input order before sorting ties.
pub fn rank<F>(names: &[String], measure: F) -> Vec<(&str, Option<u64>)>
where
    F: Fn(&str) -> Option<u64> + Sync,
{
    let cursor = AtomicUsize::new(0);
    let mut rows = thread::scope(|scope| {
        let workers: Vec<_> = (0..10.min(names.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut rows = vec![];
                    loop {
                        let i = cursor.fetch_add(1, Ordering::Relaxed);
                        let Some(name) = names.get(i) else { break };
                        rows.push((i, measure(name).filter(|ms| *ms > 0)));
                    }
                    rows
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("latency worker panicked"))
            .collect::<Vec<_>>()
    });
    rows.sort_by_key(|&(i, v)| (v.is_none(), v, i));
    rows.into_iter()
        .map(|(i, v)| (names[i].as_str(), v))
        .collect()
}

#[test]
fn ties_keep_order_and_timeouts_last() {
    let names = ["a", "b", "c", "d", "e"].map(String::from);
    assert_eq!(
        rank(&names, |n| match n {
            "a" => Some(31),
            "c" => None,
            "e" => Some(0),
            _ => Some(10),
        }),
        vec![
            ("b", Some(10)),
            ("d", Some(10)),
            ("a", Some(31)),
            ("c", None),
            ("e", None)
        ]
    );
}
