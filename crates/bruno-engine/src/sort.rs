//! The order that `Array.prototype.sort` gives in Node.js. Any stable sort gives the same one unless
//! the comparison contradicts itself, as that of requests does: one without a `seq` counts as equal
//! to all others. This follows the TimSort of V8.

/// So many wins in a row make a merge look further ahead.
const WINS: usize = 7;

/// Sorts by `less`, which says whether the first value comes before the second one.
pub fn sort<T: Clone>(items: &mut [T], less: impl Fn(&T, &T) -> bool) {
    let mut shortest = items.len();
    let mut is_odd = 0;
    while shortest >= 64 {
        is_odd |= shortest & 1;
        shortest /= 2;
    }
    shortest += is_odd;

    // The start and the end of what is sorted.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut patience = WINS;
    let mut merge = |runs: &mut Vec<(usize, usize)>, i: usize, items: &mut [T]| {
        let (_, end) = runs.remove(i + 1);
        let (start, middle) = std::mem::take(&mut runs[i]);
        runs[i] = (start, end);
        // What is in its place already.
        let start = start + gallop(&items[start..middle], 0, |a| !less(&items[middle], a));
        if start < middle {
            let last = end - middle - 1;
            let end = middle + gallop(&items[middle..end], last, |b| less(b, &items[middle - 1]));
            if middle < end {
                let (a, b) = items[start..end].split_at(middle - start);
                let merge = if a.len() <= b.len() { merge_forwards } else { merge_backwards };
                let merged = merge(a, b, &less, &mut patience);
                items[start..end].clone_from_slice(&merged);
            }
        }
    };
    let length = |runs: &[(usize, usize)], i: usize| runs[i].1 - runs[i].0;
    let mut start = 0;
    while start < items.len() {
        let rest = &mut items[start..];
        let mut end = first_run(rest, &less);
        if end < shortest {
            let known = end;
            end = shortest.min(rest.len());
            insert(&mut rest[..end], known, &less);
        }
        runs.push((start, start + end));
        start += end;
        while runs.len() > 1 {
            let n = runs.len() - 2;
            let is_balanced = |n: usize| n < 2 || length(&runs, n - 2) > length(&runs, n - 1) + length(&runs, n);
            let is_first_shorter = |n: usize| n > 0 && length(&runs, n - 1) < length(&runs, n + 1);
            if !is_balanced(n + 1) || !is_balanced(n) {
                let i = if is_first_shorter(n) { n - 1 } else { n };
                merge(&mut runs, i, items);
            } else if length(&runs, n) <= length(&runs, n + 1) {
                merge(&mut runs, n, items);
            } else {
                break;
            }
        }
    }
    while runs.len() > 1 {
        let n = runs.len() - 2;
        let i = if n > 0 && length(&runs, n - 1) < length(&runs, n + 1) { n - 1 } else { n };
        merge(&mut runs, i, items);
    }
}

/// How many values at the beginning are sorted. If they are sorted backwards, turns them around.
fn first_run<T>(items: &mut [T], less: &impl Fn(&T, &T) -> bool) -> usize {
    if items.len() < 2 {
        return items.len();
    }
    let is_down = less(&items[1], &items[0]);
    let mut end = 2;
    while end < items.len() && less(&items[end], &items[end - 1]) == is_down {
        end += 1;
    }
    if is_down {
        items[..end].reverse();
    }
    end
}

/// Puts everything from `start` into its place among the sorted values before it.
fn insert<T>(items: &mut [T], start: usize, less: &impl Fn(&T, &T) -> bool) {
    for i in start.max(1)..items.len() {
        let (mut low, mut high) = (0, i);
        while low < high {
            let middle = low + (high - low) / 2;
            if less(&items[i], &items[middle]) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        items[low..=i].rotate_right(1);
    }
}

/// How many values at the beginning are `before` something. The search begins at `hint`.
fn gallop<T>(items: &[T], hint: usize, before: impl Fn(&T) -> bool) -> usize {
    let is_later = before(&items[hint]);
    let most = if is_later { items.len() - hint } else { hint + 1 };
    let (mut last, mut offset) = (0, 1);
    while offset < most && before(&items[if is_later { hint + offset } else { hint - offset }]) == is_later {
        (last, offset) = (offset, 2 * offset + 1);
    }
    let offset = offset.min(most);
    let (mut low, mut high) =
        if is_later { (hint + last + 1, hint + offset) } else { (hint + 1 - offset, hint - last) };
    while low < high {
        let middle = low + (high - low) / 2;
        if before(&items[middle]) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    high
}

fn merge_forwards<T: Clone>(mut a: &[T], mut b: &[T], less: &impl Fn(&T, &T) -> bool, patience: &mut usize) -> Vec<T> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let mut take = |from: &mut &[T], n: usize| {
        let (first, rest) = from.split_at(n);
        out.extend_from_slice(first);
        *from = rest;
    };
    take(&mut b, 1);
    'merge: while !b.is_empty() && a.len() > 1 {
        let (mut wins_a, mut wins_b) = (0, 0);
        while wins_a < *patience && wins_b < *patience {
            if less(&b[0], &a[0]) {
                take(&mut b, 1);
                (wins_a, wins_b) = (0, wins_b + 1);
            } else {
                take(&mut a, 1);
                (wins_a, wins_b) = (wins_a + 1, 0);
            }
            if b.is_empty() || a.len() == 1 {
                break 'merge;
            }
        }
        *patience += 1;
        loop {
            *patience = (*patience - 1).max(1);
            wins_a = gallop(a, 0, |a| !less(&b[0], a));
            take(&mut a, wins_a);
            if a.len() <= 1 {
                break 'merge;
            }
            take(&mut b, 1);
            if b.is_empty() {
                break 'merge;
            }
            wins_b = gallop(b, 0, |b| less(b, &a[0]));
            take(&mut b, wins_b);
            if b.is_empty() {
                break 'merge;
            }
            take(&mut a, 1);
            if a.len() == 1 {
                break 'merge;
            }
            if wins_a < WINS && wins_b < WINS {
                break;
            }
        }
        *patience += 1;
    }
    // At most one value is left of `a`, or nothing of `b`.
    out.extend_from_slice(b);
    out.extend_from_slice(a);
    out
}

fn merge_backwards<T: Clone>(mut a: &[T], mut b: &[T], less: &impl Fn(&T, &T) -> bool, patience: &mut usize) -> Vec<T> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let mut take = |from: &mut &[T], n: usize| {
        let (rest, last) = from.split_at(from.len() - n);
        out.extend(last.iter().rev().cloned());
        *from = rest;
    };
    let last = |of: &[T]| of[of.len() - 1].clone();
    take(&mut a, 1);
    'merge: while !a.is_empty() && b.len() > 1 {
        let (mut wins_a, mut wins_b) = (0, 0);
        while wins_a < *patience && wins_b < *patience {
            if less(&last(b), &last(a)) {
                take(&mut a, 1);
                (wins_a, wins_b) = (wins_a + 1, 0);
            } else {
                take(&mut b, 1);
                (wins_a, wins_b) = (0, wins_b + 1);
            }
            if a.is_empty() || b.len() == 1 {
                break 'merge;
            }
        }
        *patience += 1;
        loop {
            *patience = (*patience - 1).max(1);
            wins_a = a.len() - gallop(a, a.len() - 1, |a| !less(&last(b), a));
            take(&mut a, wins_a);
            if a.is_empty() {
                break 'merge;
            }
            take(&mut b, 1);
            if b.len() == 1 {
                break 'merge;
            }
            wins_b = b.len() - gallop(b, b.len() - 1, |b| less(b, &last(a)));
            take(&mut b, wins_b);
            if b.len() <= 1 {
                break 'merge;
            }
            take(&mut a, 1);
            if a.is_empty() {
                break 'merge;
            }
            if wins_a < WINS && wins_b < WINS {
                break;
            }
        }
        *patience += 1;
    }
    // At most one value is left of `b`, or nothing of `a`.
    out.extend(a.iter().rev().cloned());
    out.extend(b.iter().rev().cloned());
    out.reverse();
    out
}
