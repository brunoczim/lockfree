LOOM_MAX_PREMP_SMALL?=3
LOOM_MAX_PREMP_LARGE?=2

test-loom: test-loom-small test-loom-large

test-loom-small:
	LOOM_MAX_PREEMPTIONS=$(LOOM_MAX_PREMP_SMALL) \
		cargo test --features loom-small-models

test-loom-large:
	LOOM_MAX_PREEMPTIONS=$(LOOM_MAX_PREMP_LARGE) \
		cargo test --features loom-large-models
