use super::*;
use crate::kernels::{V2_MAX_PATTERN, fill_v2_row, v2_matrix_size};
use sif_util::chars::to_chars;

#[test]
fn row_maximum_uses_direction_and_boundary_can_restart_a_run() {
    let text = ['b', 'b', 'x', 'b'];
    let bonuses = [8, 8, 8, 0, 8];
    let diag_h = [32, 32, 29, 32];
    let diag_c = [1, 1, 0, 1];
    for (forward, best_at) in [(true, 1), (false, 4)] {
        let (mut h, mut c) = ([-1; 4], [-1; 4]);
        assert_eq!(
            fill_v2_row::<true>(
                &mut h, &mut c, &diag_h, &diag_c, &text, &bonuses, 1, 'b', forward,
            ),
            (56, best_at),
        );
        assert_eq!(h, [56, 56, 53, 56]);
        assert_eq!(c, [2, 2, 0, 1]);
    }
}

#[test]
fn phases_two_through_four_ignore_unwritten_reused_slab_cells() {
    let mut text = ['z', 'z', 'a', 'X', 'B', 'B', 'x', 'x', 'B'];
    let pattern = ['a', 'b'];
    let (mut b, mut h0, mut c0) = ([-1; 9], [-1; 9], [-1; 9]);
    let mut first = [usize::MAX; 2];
    let (count, last, _, _, scanned, shape) = scan_v2(
        &mut text,
        &pattern,
        &mut b,
        &mut h0,
        &mut c0,
        &mut first,
        0,
        true,
        |ch, _| (Some(ch.to_ascii_lowercase()), 0, 0),
    );
    assert_eq!((count, last, scanned, shape), (2, 8, 9, Some((7, 14))));
    assert_eq!(first, [2, 4]);
    assert_eq!(text, ['z', 'z', 'a', 'x', 'b', 'b', 'x', 'x', 'b']);
    assert_eq!(h0, [0, 0, 16, 13, 12, 11, 10, 9, 8]);
    assert_eq!(c0, [0, 0, 1, 0, 0, 0, 0, 0, 0]);
    let (mut h, mut c) = ([i16::MAX; 14], [i16::MAX; 14]);
    assert_eq!(
        fill_v2_matrix(
            &mut h, &mut c, &h0, &c0, &text, &pattern, &b, &first, 7, 10, true, true
        ),
        (29, 4, 12, Some(vec![14, 12])),
    );
    assert_eq!(&h[..7], &h0[2..]);
    assert_eq!(&h[7..], &[i16::MAX, i16::MAX, 29, 28, 25, 24, 25]);
    assert_eq!(&c[7..], &[i16::MAX, i16::MAX, 1, 1, 0, 0, 1]);
}

#[test]
fn v2_size_guard_covers_saturated_budgets_and_i16_capacity() {
    assert!(v2_allowed(V2_MAX_PATTERN, usize::MAX, None));
    assert!(!v2_allowed(V2_MAX_PATTERN + 1, 0, None));
    assert!(v2_allowed(2, usize::MAX, Some(usize::MAX)));
    assert!(!v2_allowed(2, usize::MAX, Some(usize::MAX - 1)));
    assert_eq!(v2_matrix_size(9, 13, 3), Some((5, 15)));
    let cap = isize::MAX as usize / 2;
    assert_eq!(v2_matrix_size(0, cap - 1, 1), Some((cap, cap)));
    assert_eq!(v2_matrix_size(0, cap, 1), None);
    assert_eq!(v2_matrix_size(0, usize::MAX - 1, 2), None);
}

#[test]
fn single_forward_boundary_cutoff_is_not_a_global_argmax() {
    let input = to_chars(b"x/a a");
    let scheme = Scheme::default();
    for (forward, at, score) in [(true, 2, 34), (false, 4, 36)] {
        let result = fuzzy_match_v2(
            &scheme,
            true,
            false,
            forward,
            &input,
            &['a'],
            true,
            &mut Slab::default(),
        );
        assert_eq!(result, matched(at, at + 1, score, Some(vec![at])));
    }
}

#[test]
fn v2_backtrace_is_an_embedding_not_a_score_certificate() {
    let input = to_chars(b"aab");
    let scheme = Scheme::default();
    let query = Query {
        pattern: &['a', 'b'],
        forward: true,
        case_sensitive: true,
        normalize: false,
        with_pos: true,
    };
    for two in [false, true] {
        let actual = fuzzy_match_v2_inner(
            &scheme,
            query,
            &input,
            &mut Slab::default(),
            Disable {
                two,
                ..Disable::default()
            },
        );
        assert_eq!(actual, matched(0, 3, 36, Some(vec![2, 0])));
        // The reported path earns 36 - 3 + 16, not the matrix's 16 + 16 + 4.
        assert_eq!(
            crate::kernels::scans::calculate_score(
                0,
                3,
                query.pattern,
                true,
                scheme.initial,
                |i| (input.get(i), scheme.class(input.get(i))),
                |i| scheme.class(input.get(i)),
                |prev, class| scheme.bonus(prev, class),
            ),
            (49, Some(vec![0, 2]))
        );
    }
}

#[test]
fn scope_includes_one_predecessor_and_extends_to_the_last_tail_hit() {
    let input = to_chars(b"x-a-ab-b");
    assert_eq!(
        ascii_fuzzy_index(&input, &['a', 'b'], true, false),
        Some(1..8)
    );
    assert_eq!(ascii_fuzzy_index(&input, &['b', 'a'], true, false), None);
    assert_eq!(ascii_fuzzy_index(&input, &[], true, false), None);
}
