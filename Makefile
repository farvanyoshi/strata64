.PHONY: v1-native-frontends v1-rust-sysroot check-v1-foundation check-spec check build backend check-llvm check-calls check-linkage check-arithmetic check-native check-global check-control synth synth-core demo clean
build:
	cargo build --offline
backend:
	python3 scripts/build_llvm.py
v1-rust-sysroot:
	python3 scripts/build_v1_rust_sysroot.py
v1-native-frontends:
	python3 scripts/build_v1_native_frontends.py
check-llvm: backend
	python3 scripts/test_llvm.py
	python3 scripts/test_regalloc.py
	python3 scripts/test_llvm_rtl.py
check-calls: backend
	python3 scripts/test_calls.py
	python3 scripts/test_calls_rtl.py
	cargo test --offline --test calls
check-linkage: backend
	python3 scripts/test_linkage.py
	python3 scripts/test_units.py
	python3 scripts/test_linkage_rtl.py
	cargo test --offline --test linkage
check-arithmetic: backend
	python3 scripts/test_division.py
	python3 scripts/test_division_rtl.py
	cargo test --offline --test arithmetic
check-native: backend
	python3 scripts/test_calls.py
	python3 scripts/test_native.py
	cargo test --offline --test native --test native_faults
check-global: backend
	python3 scripts/test_regalloc.py
	python3 scripts/test_calls.py
	python3 scripts/test_global.py
	python3 scripts/test_global_rtl.py
	cargo test --offline --test native --test native_faults
check-control: build backend
	python3 scripts/test_prepared.py
	python3 scripts/test_prepared.py --counted
	python3 scripts/test_prepared.py --counted --full
	python3 scripts/test_control_flow.py
	python3 scripts/test_control_flow.py --loop-exits split
	python3 scripts/test_loop_exits.py
	python3 scripts/test_control_defaults.py
check-spec:
	python3 scripts/check_spec.py
	python3 scripts/generate_v1.py --check
check-v1-foundation: check-spec
	cargo test --offline --test v1_codec --test v1_metadata --test v1_structure --test v1_timing --test v1_deployment --test v1_image --test v1_diagnostic --test v1_assembly --test v1_verifier --test v1_verifier_oracle
	cargo test --offline --lib v1::verify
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
	python3 -c "from pathlib import Path; import shutil; [(shutil.rmtree(p) if p.is_dir() else p.unlink()) for p in Path('build').glob('*') if p.name != 'deps']"
