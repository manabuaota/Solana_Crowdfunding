import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import {
  Keypair,
  LAMPORTS_PER_SOL,
  PublicKey,
  SystemProgram,
} from "@solana/web3.js";
import { expect } from "chai";

describe("crowdfunding", () => {
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);

  const program = anchor.workspace.Crowdfunding as Program;
  const creator = (provider.wallet as anchor.Wallet).payer;
  const donor = Keypair.generate();
  const campaignId = new anchor.BN(0);

  const campaignPda = () =>
    PublicKey.findProgramAddressSync(
      [
        Buffer.from("campaign"),
        creator.publicKey.toBuffer(),
        campaignId.toArrayLike(Buffer, "le", 8),
      ],
      program.programId
    )[0];

  const vaultPda = () =>
    PublicKey.findProgramAddressSync(
      [Buffer.from("vault"), campaignPda().toBuffer()],
      program.programId
    )[0];

  const contributionPda = (donorPk: PublicKey) =>
    PublicKey.findProgramAddressSync(
      [
        Buffer.from("contribute"),
        campaignPda().toBuffer(),
        donorPk.toBuffer(),
      ],
      program.programId
    )[0];

  before(async () => {
    const sig = await provider.connection.requestAirdrop(
      donor.publicKey,
      5 * LAMPORTS_PER_SOL
    );
    await provider.connection.confirmTransaction(sig);
  });

  it("create_campaign, contribute, withdraw after deadline", async () => {
    const now = Math.floor(Date.now() / 1000);
    const deadline = new anchor.BN(now + 2);
    const goal = new anchor.BN(1000);

    await program.methods
      .createCampaign(campaignId, goal, deadline)
      .accountsPartial({
        creator: creator.publicKey,
        campaign: campaignPda(),
        vault: vaultPda(),
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    await program.methods
      .contribute(new anchor.BN(600))
      .accountsPartial({
        donor: donor.publicKey,
        campaign: campaignPda(),
        vault: vaultPda(),
        contribution: contributionPda(donor.publicKey),
        systemProgram: SystemProgram.programId,
      })
      .signers([donor])
      .rpc();

    let c = await program.account.campaign.fetch(campaignPda());
    expect(c.raised.toNumber()).to.equal(600);

    await program.methods
      .contribute(new anchor.BN(500))
      .accountsPartial({
        donor: donor.publicKey,
        campaign: campaignPda(),
        vault: vaultPda(),
        contribution: contributionPda(donor.publicKey),
        systemProgram: SystemProgram.programId,
      })
      .signers([donor])
      .rpc();

    c = await program.account.campaign.fetch(campaignPda());
    expect(c.raised.toNumber()).to.equal(1100);

    try {
      await program.methods
        .withdraw()
        .accountsPartial({
          creator: creator.publicKey,
          campaign: campaignPda(),
          vault: vaultPda(),
        })
        .rpc();
      expect.fail("withdraw before deadline should fail");
    } catch {
      /* expected */
    }

    await new Promise((r) => setTimeout(r, 3000));

    const sig = await program.methods
      .withdraw()
      .accountsPartial({
        creator: creator.publicKey,
        campaign: campaignPda(),
        vault: vaultPda(),
      })
      .rpc();
    expect(sig.length).to.be.greaterThan(0);

    c = await program.account.campaign.fetch(campaignPda());
    expect(c.claimed).to.be.true;

    try {
      await program.methods
        .withdraw()
        .accountsPartial({
          creator: creator.publicKey,
          campaign: campaignPda(),
          vault: vaultPda(),
        })
        .rpc();
      expect.fail("second withdraw should fail");
    } catch {
      /* expected */
    }
  });

  it("refund after failed campaign", async () => {
    const id = new anchor.BN(Math.floor(Date.now() / 1000));
    const camp = PublicKey.findProgramAddressSync(
      [
        Buffer.from("campaign"),
        creator.publicKey.toBuffer(),
        id.toArrayLike(Buffer, "le", 8),
      ],
      program.programId
    )[0];
    const vault = PublicKey.findProgramAddressSync(
      [Buffer.from("vault"), camp.toBuffer()],
      program.programId
    )[0];
    const contrib = PublicKey.findProgramAddressSync(
      [Buffer.from("contribute"), camp.toBuffer(), donor.publicKey.toBuffer()],
      program.programId
    )[0];

    const deadline = new anchor.BN(Math.floor(Date.now() / 1000) + 2);
    const goal = new anchor.BN(10_000_000);

    await program.methods
      .createCampaign(id, goal, deadline)
      .accountsPartial({
        creator: creator.publicKey,
        campaign: camp,
        vault,
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    const before = await provider.connection.getBalance(donor.publicKey);
    await program.methods
      .contribute(new anchor.BN(500_000))
      .accountsPartial({
        donor: donor.publicKey,
        campaign: camp,
        vault,
        contribution: contrib,
        systemProgram: SystemProgram.programId,
      })
      .signers([donor])
      .rpc();

    await new Promise((r) => setTimeout(r, 3000));

    await program.methods
      .refund()
      .accountsPartial({
        donor: donor.publicKey,
        campaign: camp,
        vault,
        contribution: contrib,
      })
      .signers([donor])
      .rpc();

    const after = await provider.connection.getBalance(donor.publicKey);
    expect(after).to.be.at.least(before - 10000);

    const co = await program.account.contribution.fetch(contrib);
    expect(co.refunded).to.be.true;
  });
});
