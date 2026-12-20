.PHONY: build run install install-user uninstall test clean

build:
	cd rust && cargo build --release -p syzygy-app

run:
	cd rust && cargo run --release -p syzygy-app

install:
	rust/packaging/install.sh

install-user:
	rust/packaging/install.sh --user

uninstall:
	rust/packaging/install.sh --uninstall

test:
	cd rust && cargo test

clean:
	cd rust && cargo clean
