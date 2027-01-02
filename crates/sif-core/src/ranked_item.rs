shared_rank! {
    /// A rank contains only coordinates into the merger's snapshot and its sort key.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct RankedItem {
        pub chunk: u32,
        pub item: u32,
        pub points: [u16; 4],
    }
}
