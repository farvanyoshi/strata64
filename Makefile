.PHONY: check build synth synth-core demo clean
build:
	cargo build --offline
check:
	python3 scripts/check.py
synth:
	python3 scripts/synthesize.py
synth-core:
	python3 scripts/synthesize_core.py
demo: build
	mkdir -p build
	target/debug/strata compile examples/arithmetic.c kernel build/arithmetic.elf
	target/debug/strata run build/arithmetic.elf --arg 6 --arg 7 --trace build/arithmetic.csv
	target/debug/strata compile examples/arithmetic.rs kernel build/rust.elf
	target/debug/strata run build/rust.elf --arg 6 --arg 7
	target/debug/strata compile examples/sum.ll sum build/sum.elf
	target/debug/strata run build/sum.elf --arg 100
clean:
	cargo clean
	rm -rf build
