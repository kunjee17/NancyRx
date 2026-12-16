# Reproducible robustness checks

`tests/corpus/nancy-v2.json` records representative Nancy 2.0.0 cases, pinned to
commit `dbdbe9428caea06c17d34a507c9216fe35abadc4`. Every case names its upstream
fixture/test and parity feature. This is a ported behavioral corpus, not execution
of CLR code. `tests/parity_corpus.rs` reports these identities on failure.

`tests/properties.rs` runs bounded generated inputs with fixed seed 202610 and
128 cases. `tests/support/boundaries.rs` is shared with the native fuzz target:
path decoding/static access, media negotiation, JSON/multipart binding, proxy
metadata and encrypted/signed token rejection. The committed regression corpus
and proptest failure file preserve discovered inputs. Add a minimal regression
and its parity/source mapping when fixing a failure.

Run normal checks serially with `just test-one properties` and
`just test-one parity_corpus`. `just fuzz-smoke` requires nightly with rust-src
and cargo-fuzz 0.13.2. It runs AddressSanitizer, six seeds, 256 iterations, fixed
seed 202610, max input 4096 bytes, a 20-second campaign limit and a 2 GiB RSS cap.
It copies seeds into a disposable corpus so generated inputs do not dirty Git.
CI runs this smoke independently of stable/MSRV checks.

For a longer local campaign:

```sh
cargo +nightly fuzz run boundaries fuzz/corpus/boundaries --fuzz-dir fuzz --dev --jobs 1 -- -max_total_time=3600 -max_len=4096 -timeout=5 -rss_limit_mb=2048
```

Copy committed seeds into the corpus first. Retain minimized failures under
`fuzz/seeds/boundaries`, reproduce them in a deterministic regression test, and
link the affected `docs/reference/nancy-v2.json` contract. Fuzzing is bounded bug
finding, not a proof that all inputs or Nancy behaviors are equivalent. Separate
integration tests cover concurrent request state isolation, streaming disconnects,
request deadlines, cookie/redirect limits and diagnostics capacity.
