.PHONY: build test check clippy fmt test-core-matrix test-hesper-matrix test-selkie-matrix test-talos-matrix factory-corpus
.PHONY: daisy-build-micro-4 daisy-check-micro-4
.PHONY: daisy-build-micro-1 daisy-check-micro-1

build:  ; cargo build --workspace
test:   ; cargo test --workspace
check:  ; cargo check --workspace
clippy: ; cargo clippy --workspace
fmt:    ; cargo fmt --all

test-core-matrix:
	$(MAKE) -C noctum-core test-matrix

test-hesper-matrix:
	$(MAKE) -C noctum-hesper test-matrix

test-selkie-matrix:
	$(MAKE) -C noctum-selkie test-matrix

test-talos-matrix:
	$(MAKE) -C noctum-talos test-matrix

factory-corpus:
	cargo run --release -p noctum-tools --bin factory_corpus_acceptance -- \
		reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx \
		target/factory-corpus.csv

daisy-%:
	$(MAKE) -C hardware/daisy $*
