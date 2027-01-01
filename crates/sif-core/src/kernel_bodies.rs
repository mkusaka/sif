verified_kernel! {
    // Length and start of the scrollbar of a list, where items have `per_line`
    // lines on average. The products do not fit in 32 bits for long lists.
    #[inline]
    fn list_scrollbar(per_line: u32, total: u32, height: u32, offset: u32) -> [bar: (u32, u32)]
    by nonlinear_arith
    requires [per_line <= 0x10000, height <= 0x10000]
    ensures [
        // No bar if everything fits. Otherwise it is visible and within the track.
        height == 0 || total as int * per_line <= height ==> bar == (0u32, 0u32),
        height > 0 && total as int * per_line > height ==>
            1 <= bar.0 && bar.1 as int + bar.0 <= height,
        total == height ==> bar.1 == 0,
    ] {
        let rows = height as u64;
        let lines = total as u64 * per_line as u64;
        if rows == 0 || lines <= rows {
            (0, 0)
        } else {
            let share = rows * rows / lines;
            let length = if share > 1 { share } else { 1 };
            let start = (rows * per_line as u64 - length) * offset as u64 / (lines - rows);
            let last = rows - length;
            if total == height {
                (length as u32, 0)
            } else {
                (length as u32, if start < last { start as u32 } else { last as u32 })
            }
        }
    }
}
