# Solana Crowdfunding (Anchor)

On-chain crowdfunding: **create campaign** → **contribute** (SOL → vault PDA) → **withdraw** (success, creator) or **refund** (failure, per donor).

## Design

| Account | Seeds | Purpose |
|--------|--------|---------|
| **Campaign** | `["campaign", creator, campaign_id]` | `creator`, `goal`, `raised`, `deadline`, `claimed` |
| **Vault** | `["vault", campaign]` | PDA (program-owned, 0 bytes) holding donated SOL |
| **Contribution** | `["contribute", campaign, donor]` | Per-donor `amount` + `refunded` (required for fair refunds) |

Refunds must return **each donor’s** share. Only tracking `raised` is not enough; this program records per-donor totals on `Contribution` PDAs.

## Instructions

1. **`create_campaign(campaign_id, goal, deadline)`** — `deadline` must be **strictly in the future**; `goal > 0`. Creates campaign + vault PDA. Log: `Campaign created: goal=…, deadline=…`
2. **`contribute(amount)`** — Before deadline; donor → vault; updates `raised` and `Contribution.amount`. Log: `Contributed: … lamports, total=…`
3. **`withdraw()`** — After deadline, `raised >= goal`, signer is creator, not yet claimed; moves **all** vault lamports to creator; sets `claimed = true`. Log: `Withdrawn: … lamports`
4. **`refund()`** — After deadline, `raised < goal`; returns this donor’s `Contribution.amount` from vault; sets `refunded = true`. Log: `Refunded: … lamports`

Vault outflows use **program-controlled lamports** on the vault PDA (standard for program-owned vaults). **Inflows** use `SystemProgram::transfer` from the donor into the vault PDA.

## Build & deploy (Devnet)

```bash
# Install: Rust, Solana CLI, Anchor (see https://www.anchor-lang.com/docs/installation)

cd gitwork
anchor build
# Update program id everywhere:
anchor keys sync
# Or: solana-keygen new -o target/deploy/crowdfunding-keypair.json && anchor keys sync

solana config set --url devnet
solana airdrop 2  # if needed
anchor deploy
```

After deploy, your **Program ID** is in `target/deploy/crowdfunding-keypair.json` (pubkey) and `Anchor.toml` / `declare_id!`.

## Client: PDAs

```ts
import { PublicKey } from "@solana/web3.js";

const [campaign] = PublicKey.findProgramAddressSync(
  [
    Buffer.from("campaign"),
    creator.toBuffer(),
    new BN(campaignId).toArrayLike(Buffer, "le", 8),
  ],
  programId
);
const [vault] = PublicKey.findProgramAddressSync(
  [Buffer.from("vault"), campaign.toBuffer()],
  programId
);
const [contribution] = PublicKey.findProgramAddressSync(
  [Buffer.from("contribute"), campaign.toBuffer(), donor.toBuffer()],
  programId
);
```

## Test checklist (matches your brief)

| Step | Expected |
|------|----------|
| Create campaign (goal = 1000 lamports example, deadline future) | OK |
| Contribute 600 | `raised = 600` |
| Contribute 500 | `raised = 1100` |
| Withdraw before deadline | **Fail** |
| After deadline, withdraw | **OK**; vault drained |
| Withdraw again | **Fail** (already claimed) |
| Failed campaign: after deadline, each donor calls `refund` | Each gets their `Contribution.amount` back |

Use **lamports** in tests (e.g. `1000n`, not “SOL” × 1e9 unless you convert). For “1000 SOL” style tests, use `1_000n * LAMPORTS_PER_SOL`.

## Test transaction signatures

Run integration tests and copy signatures from logs or [Solana Explorer](https://explorer.solana.com/?cluster=devnet):

```bash
anchor test
```

Or submit txs from your app and record each signature Explorer shows.

## Project layout

```
programs/crowdfunding/src/lib.rs   # Program
Anchor.toml
```

## Common pitfalls (addressed)

- Donations go to the **vault PDA**, not the creator.
- Withdraw only if **deadline passed** and **goal met**; **refund** only if **goal not met** and deadline passed.
- **`claimed`** blocks double withdrawal.
- No `unwrap()` in program paths; uses `require!`, `checked_*`, custom `ErrorCode`.
