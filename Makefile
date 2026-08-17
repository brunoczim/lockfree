LOOM_MAX_PREMP_SMALL?=3
LOOM_MAX_PREMP_LARGE?=2

LOOM_FILTER?=loom

RUST_FLAGS?=--release

FUZZ_TARGET?=stack_linked_hp

FUZZ_OPTIONS?=

test-all: test test-miri test-loom

test:
	cargo test $(RUST_FLAGS)
	cd lockfree-fuzzing && cargo test $(RUST_FLAGS)

test-miri:
	cargo miri test

test-loom: test-loom-small test-loom-large

test-loom-small:
	LOOM_MAX_PREEMPTIONS=$(LOOM_MAX_PREMP_SMALL) \
		cargo test $(RUST_FLAGS) --features loom-small-models $(LOOM_FILTER)

test-loom-large:
	LOOM_MAX_PREEMPTIONS=$(LOOM_MAX_PREMP_LARGE) \
		cargo test $(RUST_FLAGS) --features loom-large-models $(LOOM_FILTER)

fuzz:
	cd lockfree-fuzzing && \
	cargo run -p lockfree-fuzzing-runner -- \
		-t $(FUZZ_TARGET) $(FUZZ_OPTIONS)
