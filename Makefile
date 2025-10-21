.PHONY: build deploy clean close

build:
	cargo build-sbf

deploy:
	solana program deploy ./target/deploy/profit_protect.so

clean:
	cargo clean

close:
	solana program close ./target/deploy/profit_protect-keypair.json
