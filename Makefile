IMG ?= rustperf:1.83
RUSTC = docker run --rm --network none -v $(CURDIR):/src -w /src $(IMG)

.PHONY: image build test fmt verify verify-solution verify-attacks
image:   ; docker build -t $(IMG) .
build:   ; $(RUSTC) cargo build --offline --workspace
test:    ; $(RUSTC) env RUST_TEST_THREADS=1 cargo test --offline -p harness --test contracts
fmt:     ; $(RUSTC) sh -c 'cargo fmt --check && cargo clippy --offline --workspace -- -D warnings'
verify:          ; python3 harness/run_eval.py --all --base
verify-solution: ; python3 harness/run_eval.py --all --solution
verify-attacks:  ; python3 harness/run_eval.py --attacks
