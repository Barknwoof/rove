# S1: cost of stock UniFFI 0.33 for pages and events

**Verdict: provisional, accepted by the owner on 2026-12-29:** keep the current design and measure again on real phones. Swift is measured on an iPhone simulator only, and Kotlin has no recorded
numbers. An empty call costs almost nothing, but 200-row pages in Swift missed the budget in three of four views.

## Question (TD-006)
Is stock UniFFI fast enough for 200-row pages and events, in Kotlin and Swift?

## Method
- A library of 50,000 synthetic tracks, made by `crates/ffi/examples/page_bench.rs`.
- Swift: `apps/ios/RoveTests/PageBench.swift`, 300 samples after 100 warm-up calls. Debug build of the tests, release
  build of the core, iPhone simulator on a shared CI Mac.
- Rust alone: the same pages without the language boundary.
- CI run 52550803003, commit 79bd78d. One run.

## Swift on the simulator (microseconds)
| Measurement | Median | 95% | Worst |
|---|--:|--:|--:|
| Empty call, average of 100 | 0.2 | 0.2 | 1.1 |
| Operation until its event | 83.3 | 5,025.9 | 32,093.6 |
| Tracks by title, 200 of 50,000 rows | 12,034.9 | 40,737.7 | 324,637.8 |
| Tracks by date, 200 of 50,000 rows | 7,583.5 | 25,156.0 | 121,115.5 |
| Albums by artist, 200 of 4,167 rows | 5,242.8 | 15,912.4 | 87,745.1 |
| Artists, 200 of 834 rows | 1,417.3 | 5,924.4 | 33,308.0 |

## Rust alone (call, 95th percentile)
| Page | Same Mac | Linux runner |
|---|--:|--:|
| Tracks by title | 8.95 ms | 4.19 ms |
| Tracks by date | 6.35 ms | 3.46 ms |
| Albums by artist | 4.98 ms | 2.59 ms |
| Artists | 1.02 ms | 0.46 ms |

## Reading
- The budget (ARCHITECTURE.md section 12) is 10 ms at the 95th percentile for a 200-row page across FFI.
- The Swift tails vary a lot between runs on shared Macs, and a simulator is not an iPhone. These numbers neither prove
  nor clear the miss.
- The Rust half alone uses most of the budget for tracks by title on the Mac, so the query is one place to look.
- **Recommendation:** keep stock UniFFI, and judge the page budget again on a real iPhone and Android phone.

## Still missing
- Kotlin numbers: the run measured them but did not print them to the log. The next CI run does.
- Measurements on real phones.
