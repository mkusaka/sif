# Folded rune scan instruction counts

Apple Silicon, Rust 1.101.0 release, baseline `7f187c3`. Each number is the
median of seven interleaved `/usr/bin/time -l` trials with `--threads=1` and
stdout redirected to `/dev/null`. Backward uses `--tiebreak=end`. Counts
include input, sorting, output and kernel instructions, not just matching.

Run one corpus at a time; on a loaded host pass individual `--query` values
for the denser corpora to keep each run short:

```sh
python3 benches/exact-scan.py "$BASE" "$SIF" --rounds 7 --corpus fold-one
python3 benches/exact-scan.py "$BASE" "$SIF" --rounds 7 --corpus paths \
    --query "'main" --query main --query '!main' --query zqx --query "'rareq"
```

- `paths`: 200,000 short ASCII path controls.
- `fold-short`: 100,000 short paths with one accent in the directory name.
- `fold-cjk` and `fold-kana`: 100,000 dense CJK or accent/kana records, with
  embedded ASCII path components; the CJK corpus includes records with and
  without the fold flag.
- The remaining corpora use 20,000 lines of 800 scalars. `fold-ascii` is the
  byte-backed control. `fold-one` and `fold-five` insert accents at varying
  offsets. `fold-many` uses a dense accent run and `fold-alternating` mixes
  ASCII and accents periodically. `fold-adversarial` replaces the body with
  `a`s and one accent, without any `b`.
- `main` is a frequent hit, including some hits through case or normalization;
  `'rareq` hits about one row in 101 and `zqx` never hits. Exact, fuzzy and
  inverted queries are each measured in both directions.

Across all 96 cases the largest increase was 0.47%
(`fold-short` / `zqx` / backward); the largest reduction was 92.51%
(`fold-adversarial` / `'aaab` / forward).

| Corpus / query / direction | Before | After | Change |
| --- | ---: | ---: | ---: |
| paths / `'main` / forward | 191,605,515 | 189,428,244 | -1.14% |
| paths / `'main` / backward | 196,340,216 | 194,813,492 | -0.78% |
| paths / `main` / forward | 248,499,867 | 248,333,898 | -0.07% |
| paths / `main` / backward | 253,495,888 | 253,083,452 | -0.16% |
| paths / `!main` / forward | 249,234,161 | 247,538,753 | -0.68% |
| paths / `!main` / backward | 240,546,161 | 240,626,531 | +0.03% |
| paths / `zqx` / forward | 129,555,035 | 129,692,433 | +0.11% |
| paths / `zqx` / backward | 129,593,995 | 129,609,311 | +0.01% |
| paths / `'rareq` / forward | 159,685,978 | 159,897,284 | +0.13% |
| paths / `'rareq` / backward | 158,930,975 | 159,205,514 | +0.17% |
| fold-ascii / `'main` / forward | 97,410,743 | 95,484,786 | -1.98% |
| fold-ascii / `'main` / backward | 139,268,075 | 98,258,928 | -29.45% |
| fold-ascii / `main` / forward | 157,888,961 | 154,976,457 | -1.84% |
| fold-ascii / `main` / backward | 158,142,839 | 155,354,823 | -1.76% |
| fold-ascii / `!main` / forward | 90,604,209 | 88,982,694 | -1.79% |
| fold-ascii / `!main` / backward | 131,366,479 | 90,773,583 | -30.90% |
| fold-ascii / `zqx` / forward | 80,344,797 | 70,677,342 | -12.03% |
| fold-ascii / `zqx` / backward | 80,224,261 | 70,429,121 | -12.21% |
| fold-ascii / `'rareq` / forward | 125,266,949 | 94,713,921 | -24.39% |
| fold-ascii / `'rareq` / backward | 115,830,447 | 72,894,894 | -37.07% |
| fold-short / `'main` / forward | 288,979,872 | 289,231,279 | +0.09% |
| fold-short / `'main` / backward | 272,830,704 | 273,262,444 | +0.16% |
| fold-short / `main` / forward | 251,085,871 | 251,901,745 | +0.32% |
| fold-short / `main` / backward | 253,082,345 | 253,824,955 | +0.29% |
| fold-short / `!main` / forward | 326,044,999 | 326,178,480 | +0.04% |
| fold-short / `!main` / backward | 303,016,300 | 303,582,818 | +0.19% |
| fold-short / `zqx` / forward | 175,747,460 | 176,490,663 | +0.42% |
| fold-short / `zqx` / backward | 175,679,003 | 176,498,397 | +0.47% |
| fold-short / `'rareq` / forward | 273,895,198 | 274,295,505 | +0.15% |
| fold-short / `'rareq` / backward | 262,218,335 | 262,350,458 | +0.05% |
| fold-one / `'main` / forward | 651,636,801 | 257,700,431 | -60.45% |
| fold-one / `'main` / backward | 778,118,186 | 269,810,183 | -65.33% |
| fold-one / `main` / forward | 523,317,782 | 421,771,808 | -19.40% |
| fold-one / `main` / backward | 524,464,857 | 423,710,450 | -19.21% |
| fold-one / `!main` / forward | 769,822,361 | 377,604,206 | -50.95% |
| fold-one / `!main` / backward | 890,435,265 | 380,173,820 | -57.30% |
| fold-one / `zqx` / forward | 315,005,678 | 194,689,222 | -38.20% |
| fold-one / `zqx` / backward | 319,474,640 | 197,138,378 | -38.29% |
| fold-one / `'rareq` / forward | 814,817,045 | 451,156,035 | -44.63% |
| fold-one / `'rareq` / backward | 721,575,765 | 208,621,935 | -71.09% |
| fold-five / `'main` / forward | 669,845,662 | 285,693,488 | -57.35% |
| fold-five / `'main` / backward | 795,046,142 | 304,069,610 | -61.75% |
| fold-five / `main` / forward | 529,024,558 | 431,057,680 | -18.52% |
| fold-five / `main` / backward | 532,427,835 | 437,051,792 | -17.91% |
| fold-five / `!main` / forward | 791,250,155 | 408,417,187 | -48.38% |
| fold-five / `!main` / backward | 914,970,070 | 423,500,225 | -53.71% |
| fold-five / `zqx` / forward | 327,965,123 | 212,922,523 | -35.08% |
| fold-five / `zqx` / backward | 328,102,160 | 211,649,994 | -35.49% |
| fold-five / `'rareq` / forward | 830,981,282 | 491,667,099 | -40.83% |
| fold-five / `'rareq` / backward | 737,176,274 | 245,792,149 | -66.66% |
| fold-many / `'main` / forward | 2,624,970,084 | 2,620,936,726 | -0.15% |
| fold-many / `'main` / backward | 3,412,720,105 | 3,406,992,100 | -0.17% |
| fold-many / `main` / forward | 2,201,793,638 | 2,206,401,186 | +0.21% |
| fold-many / `main` / backward | 2,207,009,764 | 2,205,170,747 | -0.08% |
| fold-many / `!main` / forward | 2,826,473,912 | 2,817,238,002 | -0.33% |
| fold-many / `!main` / backward | 3,615,088,059 | 3,598,129,528 | -0.47% |
| fold-many / `zqx` / forward | 1,661,537,593 | 1,662,632,735 | +0.07% |
| fold-many / `zqx` / backward | 1,655,172,151 | 1,654,143,825 | -0.06% |
| fold-many / `'rareq` / forward | 2,982,613,983 | 2,964,992,677 | -0.59% |
| fold-many / `'rareq` / backward | 2,978,948,875 | 2,964,653,527 | -0.48% |
| fold-alternating / `'main` / forward | 1,497,707,925 | 1,495,800,980 | -0.13% |
| fold-alternating / `'main` / backward | 1,706,933,868 | 1,703,538,223 | -0.20% |
| fold-alternating / `main` / forward | 1,239,534,072 | 1,240,113,668 | +0.05% |
| fold-alternating / `main` / backward | 1,239,301,840 | 1,239,982,275 | +0.05% |
| fold-alternating / `!main` / forward | 1,637,358,215 | 1,635,112,310 | -0.14% |
| fold-alternating / `!main` / backward | 1,849,524,099 | 1,842,860,956 | -0.36% |
| fold-alternating / `zqx` / forward | 1,009,661,811 | 1,009,536,334 | -0.01% |
| fold-alternating / `zqx` / backward | 1,009,147,255 | 1,009,640,216 | +0.05% |
| fold-alternating / `'rareq` / forward | 1,643,160,235 | 1,639,946,946 | -0.20% |
| fold-alternating / `'rareq` / backward | 1,643,249,867 | 1,639,842,094 | -0.21% |
| fold-cjk / `'main` / forward | 1,428,344,493 | 1,431,860,900 | +0.25% |
| fold-cjk / `'main` / backward | 1,432,910,218 | 1,437,065,109 | +0.29% |
| fold-cjk / `main` / forward | 1,271,443,269 | 1,272,883,354 | +0.11% |
| fold-cjk / `main` / backward | 1,273,054,363 | 1,274,271,102 | +0.10% |
| fold-cjk / `!main` / forward | 1,622,752,362 | 1,625,865,956 | +0.19% |
| fold-cjk / `!main` / backward | 1,619,490,701 | 1,622,570,820 | +0.19% |
| fold-cjk / `zqx` / forward | 1,069,687,657 | 1,070,393,310 | +0.07% |
| fold-cjk / `zqx` / backward | 1,074,046,464 | 1,074,949,208 | +0.08% |
| fold-cjk / `'rareq` / forward | 1,337,718,033 | 1,340,983,751 | +0.24% |
| fold-cjk / `'rareq` / backward | 1,339,373,491 | 1,339,036,455 | -0.03% |
| fold-kana / `'main` / forward | 1,431,603,958 | 1,435,602,919 | +0.28% |
| fold-kana / `'main` / backward | 1,439,397,113 | 1,443,404,029 | +0.28% |
| fold-kana / `main` / forward | 1,303,790,895 | 1,306,525,154 | +0.21% |
| fold-kana / `main` / backward | 1,306,177,964 | 1,309,047,945 | +0.22% |
| fold-kana / `!main` / forward | 1,601,002,163 | 1,604,210,900 | +0.20% |
| fold-kana / `!main` / backward | 1,600,885,753 | 1,604,896,116 | +0.25% |
| fold-kana / `zqx` / forward | 1,007,422,570 | 1,010,279,263 | +0.28% |
| fold-kana / `zqx` / backward | 1,007,295,804 | 1,010,005,383 | +0.27% |
| fold-kana / `'rareq` / forward | 1,410,918,883 | 1,414,445,542 | +0.25% |
| fold-kana / `'rareq` / backward | 1,411,072,394 | 1,414,378,031 | +0.23% |
| fold-adversarial / `'aaab` / forward | 2,835,688,423 | 212,423,786 | -92.51% |
| fold-adversarial / `'aaab` / backward | 723,030,168 | 204,933,040 | -71.66% |
| fold-adversarial / `aaab` / forward | 329,418,951 | 211,406,953 | -35.82% |
| fold-adversarial / `aaab` / backward | 320,243,434 | 198,261,482 | -38.09% |
| fold-adversarial / `!aaab` / forward | 3,084,612,175 | 457,427,898 | -85.17% |
| fold-adversarial / `!aaab` / backward | 959,704,638 | 443,533,088 | -53.78% |
