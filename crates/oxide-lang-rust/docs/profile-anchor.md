---
id: profile-anchor
title: Anchor and Solana
group: Languages
order: 31
summary: Solana programs written with Anchor: Anchor.toml's completion and inspections, Sync Anchor Keys, Anchor and Surfpool run configurations, and the Solana tool window (cluster, wallet, programs, deploying, an explorer).
---
A project with an `Anchor.toml` turns on the **Anchor (Solana)** profile beside Rust's: Rust and Cargo work as in any Rust project (see [Rust](doc:profile-rust)), and these come with it.

## Anchor.toml

- **Completion** of its sections (`[provider]`, `[programs.devnet]`, `[test.validator]`…), each section's keys, and values: clusters, package managers, `true`/`false`. In a `[programs.*]` section it offers the workspace's programs with their keypairs' IDs.

![Completion of Anchor.toml's sections, each with what it's for](screenshot:anchor-toml-completion)

- **Inspections** (Settings ▸ Editor ▸ Inspections ▸ Rust ▸ Anchor): a program ID that isn't a Solana address; one that isn't its keypair's in `target/deploy` (also on a program's `declare_id!`), with **Use …** and **Sync Anchor Keys** as fixes; a program the workspace's `programs/` folder doesn't have; an unknown cluster; a wallet file that isn't there.

## Sync Anchor Keys

{{action:anchor.syncKeys}} writes each program's keypair address (from `target/deploy/<program>-keypair.json`, made by the first build) into `Anchor.toml`'s `[programs.*]` tables and the program's `declare_id!`, as `anchor keys sync` does, keeping the rest of the files as they are. It needs no tool installed.

## Run configurations

The **Anchor** run configuration runs `anchor build`, `test`, `deploy`, `localnet`, `keys sync`, `idl build`, `clean` or a script of `[scripts]` (`anchor run`), against a cluster you choose (else `Anchor.toml`'s), with more arguments if you like. A project gets **Anchor Build** and **Anchor Test** at once. Its **Surfpool localnet** command starts Surfpool (`surfpool start`), a local network that fetches mainnet's accounts as they're used. Anchor and Surfpool must be installed (`avm`, Surfpool's installer); see [Run configurations](doc:run-configurations).

## The Solana tool window

- **Cluster:** Solana's (localnet, devnet, testnet, mainnet), `Anchor.toml`'s, and your own networks from **Settings ▸ Languages & Frameworks ▸ Rust ▸ Solana ▸ Custom networks** (`staging = https://rpc.example.org`, a line each). Picking one asks it again; **Refresh** too.
- **Wallet:** the address of `Anchor.toml`'s `provider.wallet` (else `~/.config/solana/id.json`, or the keypair the settings name) and its balance; **Copy Address**, and **Airdrop 1 SOL** on clusters other than mainnet. Only the keypair's public half is read; nothing of it is sent.
- **Programs:** each program in `programs/`, its ID and whether it's deployed on the cluster; **Copy ID**, **Deploy** (an Anchor deploy of that program to the cluster, in the Run window) and **Explorer** (its page in the Solana Explorer).
- **Explorer:** paste an address or a transaction's signature and **Look Up** shows its account or transaction as the cluster gives it; **Open in Solana Explorer** opens its page.

The window asks the cluster only when it's shown, and when you pick or refresh.

![The Solana tool window: the cluster, the wallet's address and balance, the workspace's program and whether it's deployed, and the explorer](screenshot:solana-window)
