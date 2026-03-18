//! Crowdfunding program: campaigns, PDA vault, withdraw (success) / refund (failure).
//! Per-donor `Contribution` PDAs record each donor's lamports for correct refunds.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::{
    program::{invoke, invoke_signed},
    system_instruction,
};

declare_id!("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS");

#[program]
pub mod crowdfunding {
    use super::*;

    /// Create a campaign and an empty vault PDA for this campaign.
    pub fn create_campaign(
        ctx: Context<CreateCampaign>,
        campaign_id: u64,
        goal: u64,
        deadline: i64,
    ) -> Result<()> {
        require!(goal > 0, ErrorCode::InvalidGoal);

        let clock = Clock::get()?;
        require!(
            deadline > clock.unix_timestamp,
            ErrorCode::InvalidDeadline
        );

        let campaign = &mut ctx.accounts.campaign;
        campaign.creator = ctx.accounts.creator.key();
        campaign.goal = goal;
        campaign.raised = 0;
        campaign.deadline = deadline;
        campaign.claimed = false;

        let campaign_key = campaign.key();
        let bump = ctx.bumps.vault;
        let rent = Rent::get()?.minimum_balance(0);
        let signer: &[&[u8]] = &[b"vault", campaign_key.as_ref(), &[bump]];

        invoke_signed(
            &system_instruction::create_account(
                ctx.accounts.creator.key,
                ctx.accounts.vault.key,
                rent,
                0,
                ctx.program_id,
            ),
            &[
                ctx.accounts.creator.to_account_info(),
                ctx.accounts.vault.to_account_info(),
                ctx.accounts.system_program.to_account_info(),
            ],
            &[signer],
        )?;

        msg!("Campaign created: goal={}, deadline={}", goal, deadline);
        Ok(())
    }

    /// Donor sends SOL into the campaign vault; tracks per-donor total for refunds.
    pub fn contribute(ctx: Context<Contribute>, amount: u64) -> Result<()> {
        require!(amount > 0, ErrorCode::ZeroAmount);

        let clock = Clock::get()?;
        let campaign = &ctx.accounts.campaign;
        require!(
            clock.unix_timestamp < campaign.deadline,
            ErrorCode::CampaignEnded
        );
        require!(!campaign.claimed, ErrorCode::AlreadyClaimed);

        let contribution = &mut ctx.accounts.contribution;
        require!(!contribution.refunded, ErrorCode::AlreadyRefunded);

        invoke(
            &system_instruction::transfer(
                ctx.accounts.donor.key,
                ctx.accounts.vault.key,
                amount,
            ),
            &[
                ctx.accounts.donor.to_account_info(),
                ctx.accounts.vault.to_account_info(),
                ctx.accounts.system_program.to_account_info(),
            ],
        )?;

        contribution.amount = contribution
            .amount
            .checked_add(amount)
            .ok_or(ErrorCode::MathOverflow)?;

        let campaign_mut = &mut ctx.accounts.campaign;
        campaign_mut.raised = campaign_mut
            .raised
            .checked_add(amount)
            .ok_or(ErrorCode::MathOverflow)?;

        msg!(
            "Contributed: {} lamports, total={}",
            amount,
            campaign_mut.raised
        );
        Ok(())
    }

    /// Creator withdraws all lamports from the vault PDA after deadline if goal met (once).
    /// Outflow from the vault PDA is authorized only inside this program (program-owned vault).
    pub fn withdraw(ctx: Context<Withdraw>) -> Result<()> {
        let clock = Clock::get()?;
        let campaign = &mut ctx.accounts.campaign;

        require!(
            clock.unix_timestamp >= campaign.deadline,
            ErrorCode::DeadlineNotPassed
        );
        require!(campaign.raised >= campaign.goal, ErrorCode::GoalNotReached);
        require!(!campaign.claimed, ErrorCode::AlreadyClaimed);
        require_keys_eq!(
            campaign.creator,
            ctx.accounts.creator.key(),
            ErrorCode::NotCreator
        );

        let vault_ai = ctx.accounts.vault.to_account_info();
        let total: u64 = vault_ai.lamports();
        require!(total > 0, ErrorCode::EmptyVault);

        let creator_ai = ctx.accounts.creator.to_account_info();
        **vault_ai.try_borrow_mut_lamports()? = 0;
        **creator_ai.try_borrow_mut_lamports()? = creator_ai
            .lamports()
            .checked_add(total)
            .ok_or(ErrorCode::MathOverflow)?;

        campaign.claimed = true;
        msg!("Withdrawn: {} lamports", total);
        Ok(())
    }

    /// After failed campaign (past deadline, raised < goal), donor reclaims their share.
    pub fn refund(ctx: Context<Refund>) -> Result<()> {
        let clock = Clock::get()?;
        let campaign = &ctx.accounts.campaign;

        require!(
            clock.unix_timestamp >= campaign.deadline,
            ErrorCode::DeadlineNotPassedRefund
        );
        require!(campaign.raised < campaign.goal, ErrorCode::GoalReachedNoRefund);
        require!(!campaign.claimed, ErrorCode::AlreadyClaimed);

        let contribution = &mut ctx.accounts.contribution;
        require!(!contribution.refunded, ErrorCode::AlreadyRefunded);
        let amount = contribution.amount;
        require!(amount > 0, ErrorCode::NothingToRefund);

        let vault_ai = ctx.accounts.vault.to_account_info();
        require!(
            vault_ai.lamports() >= amount,
            ErrorCode::InsufficientVault
        );

        let donor_ai = ctx.accounts.donor.to_account_info();
        **vault_ai.try_borrow_mut_lamports()? = vault_ai
            .lamports()
            .checked_sub(amount)
            .ok_or(ErrorCode::MathOverflow)?;
        **donor_ai.try_borrow_mut_lamports()? = donor_ai
            .lamports()
            .checked_add(amount)
            .ok_or(ErrorCode::MathOverflow)?;

        contribution.refunded = true;
        msg!("Refunded: {} lamports", amount);
        Ok(())
    }
}

#[account]
#[derive(InitSpace)]
pub struct Campaign {
    pub creator: Pubkey,
    pub goal: u64,
    pub raised: u64,
    pub deadline: i64,
    pub claimed: bool,
}

#[account]
#[derive(InitSpace)]
pub struct Contribution {
    pub amount: u64,
    pub refunded: bool,
}

#[derive(Accounts)]
#[instruction(campaign_id: u64)]
pub struct CreateCampaign<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,
    #[account(
        init,
        payer = creator,
        space = 8 + Campaign::INIT_SPACE,
        seeds = [b"campaign", creator.key().as_ref(), &campaign_id.to_le_bytes()],
        bump
    )]
    pub campaign: Account<'info, Campaign>,
    /// CHECK: PDA vault; created in instruction.
    #[account(
        mut,
        seeds = [b"vault", campaign.key().as_ref()],
        bump
    )]
    pub vault: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Contribute<'info> {
    #[account(mut)]
    pub donor: Signer<'info>,
    #[account(mut)]
    pub campaign: Account<'info, Campaign>,
    #[account(
        mut,
        seeds = [b"vault", campaign.key().as_ref()],
        bump
    )]
    pub vault: UncheckedAccount<'info>,
    #[account(
        init_if_needed,
        payer = donor,
        space = 8 + Contribution::INIT_SPACE,
        seeds = [b"contribute", campaign.key().as_ref(), donor.key().as_ref()],
        bump
    )]
    pub contribution: Account<'info, Contribution>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Withdraw<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,
    #[account(
        mut,
        has_one = creator @ ErrorCode::NotCreator
    )]
    pub campaign: Account<'info, Campaign>,
    #[account(
        mut,
        seeds = [b"vault", campaign.key().as_ref()],
        bump
    )]
    pub vault: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct Refund<'info> {
    #[account(mut)]
    pub donor: Signer<'info>,
    #[account(mut)]
    pub campaign: Account<'info, Campaign>,
    #[account(
        mut,
        seeds = [b"vault", campaign.key().as_ref()],
        bump
    )]
    pub vault: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [b"contribute", campaign.key().as_ref(), donor.key().as_ref()],
        bump,
        constraint = contribution.amount > 0 @ ErrorCode::NothingToRefund
    )]
    pub contribution: Account<'info, Contribution>,
}

#[error_code]
pub enum ErrorCode {
    #[msg("Deadline must be in the future")]
    InvalidDeadline,
    #[msg("Goal must be positive")]
    InvalidGoal,
    #[msg("Amount must be positive")]
    ZeroAmount,
    #[msg("Campaign is past deadline; no more contributions")]
    CampaignEnded,
    #[msg("Funds already withdrawn by creator")]
    AlreadyClaimed,
    #[msg("You already refunded this campaign")]
    AlreadyRefunded,
    #[msg("Math overflow")]
    MathOverflow,
    #[msg("Cannot withdraw before deadline")]
    DeadlineNotPassed,
    #[msg("Goal not reached")]
    GoalNotReached,
    #[msg("Only the campaign creator may withdraw")]
    NotCreator,
    #[msg("Vault is empty")]
    EmptyVault,
    #[msg("Cannot refund before deadline")]
    DeadlineNotPassedRefund,
    #[msg("Campaign succeeded; use is not a refund case")]
    GoalReachedNoRefund,
    #[msg("No contribution to refund")]
    NothingToRefund,
    #[msg("Vault does not hold enough lamports")]
    InsufficientVault,
}
