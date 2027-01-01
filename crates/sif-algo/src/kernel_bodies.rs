verified_kernel! {
    #[inline]
    fn index_at(index: usize, len: usize, forward: bool) -> [mapped: usize]
    requires [index < len]
    ensures [
        mapped < len,
        forward ==> mapped == index,
        !forward ==> mapped as int + index + 1 == len,
    ] {
        if forward { index } else { len - index - 1 }
    }
}

verified_kernel! {
    #[inline]
    fn reversed_span(start: usize, end: usize, len: usize) -> [span: (usize, usize)]
    requires [start <= end, end <= len]
    ensures [
        span.0 <= span.1 <= len,
        span.1 as int - span.0 == end as int - start,
        span.0 as int + end == len,
        span.1 as int + start == len,
    ] {
        (len - end, len - start)
    }
}
