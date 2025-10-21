// use solana_program::{
//     account_info::AccountInfo, entrypoint, entrypoint::ProgramResult, msg, pubkey::Pubkey,
// };
use solana_program::{
    account_info::{next_account_info, AccountInfo},
    entrypoint,
    entrypoint::ProgramResult,
    msg,
    // system_instruction::transfer,
    // program::invoke,
    program_error::ProgramError,
    pubkey::pubkey,
    pubkey::Pubkey,
};
// use solana_system_interface::instruction::transfer;
use spl_token::{solana_program::program_pack::Pack, state::Account as TokenAccount};
use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq, Error)]
pub enum ErrorCode {
    /// Profit is below the minimum threshold, transaction reverted. （0x64 = 100）
    #[error("Profit is below threshold, transaction reverted.")]
    NotEnoughProfit = 100,
}

impl From<ErrorCode> for ProgramError {
    fn from(e: ErrorCode) -> Self {
        ProgramError::Custom(e as u32)
    }
}
impl TryFrom<u32> for ErrorCode {
    type Error = ProgramError;
    fn try_from(error: u32) -> Result<Self, Self::Error> {
        match error {
            0 => Ok(ErrorCode::NotEnoughProfit),
            _ => Err(ProgramError::InvalidArgument),
        }
    }
}

entrypoint!(process_instruction);

// pub struct Transfer<'info> {
//     #[account(mut)]
//     pub payer: Signer<'info>,
//     pub system_program: Program<'info, System>,
// }
// instruction_data = (min_profit:u64, before_amount: u64)

pub fn process_instruction(
    _program_id: &Pubkey,
    accounts: &[AccountInfo],
    instruction_data: &[u8],
) -> ProgramResult {
    let data = instruction_data;

    // 解析参数
    if data.len() < 16 {
        return Err(ProgramError::InvalidInstructionData);
    }
    let min_profit = u64::from_le_bytes(data[0..8].try_into().unwrap());
    let before_amount = u64::from_le_bytes(data[8..16].try_into().unwrap());

    let account_info_iter: &mut std::slice::Iter<'_, AccountInfo<'_>> = &mut accounts.iter();

    // signer account
    let payer = next_account_info(account_info_iter)?;
    if payer.is_signer != true {
        msg!("Payer must is signer");
        return Err(ProgramError::MissingRequiredSignature);
    }
    if !payer.is_writable {
        msg!("Payer must be writable");
        return Err(ProgramError::InvalidAccountData); // or custom error
    }

    // 利润检查账户
    let user = next_account_info(account_info_iter)?;

    let to_recipient = next_account_info(account_info_iter)?;
    if !to_recipient.is_writable {
        msg!("Recipient must be writable");
        return Err(ProgramError::InvalidAccountData); // or custom error
    }

    // The system program is a required account to invoke a system instruction
    let _system_program = next_account_info(account_info_iter)?;

    // let after_amount = payer.lamports();
    let after_amount = read_account_balance(user).unwrap();
    msg!("{} = {}", user.key, after_amount);
    let profit = after_amount.saturating_sub(before_amount);
    msg!(
        "{} - {} = {} [{}]",
        after_amount,
        before_amount,
        after_amount as i64 - before_amount as i64,
        min_profit
    );
    if profit < min_profit {
        msg!("No profitable arbitrage found");
        return Err(ErrorCode::NotEnoughProfit.into());
    }
    // msg!("Report: profit={}", profit);

    // let fee = (profit as f64 * 0.1) as u64;
    // let ix = transfer(payer.key, to_recipient.key, fee);
    // invoke(
    //     &ix,
    //     &[payer.clone(), to_recipient.clone(), system_program.clone()],
    // )?;
    // msg!("Report: profit={}", profit);

    Ok(())
}

/// 读取账户余额（支持原生SOL和SPL代币账户）
fn read_account_balance(account_info: &AccountInfo) -> Result<u64, ProgramError> {
    // 检查账户所有者来判断类型
    let system_program_id = pubkey!("11111111111111111111111111111111");
    let token_program_id = pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

    if account_info.owner == &system_program_id {
        // 原生 SOL 账户
        Ok(account_info.lamports())
    } else if account_info.owner == &token_program_id {
        // SPL 代币账户 - 需要解析代币账户数据
        read_token_account_balance(account_info)
    } else {
        Err(ProgramError::InvalidAccountData)
    }
}

/// 解析 SPL 代币账户余额
fn read_token_account_balance(account_info: &AccountInfo) -> Result<u64, ProgramError> {
    let account_data = account_info.try_borrow_data()?;

    match TokenAccount::unpack(&account_data) {
        Ok(token_account) => Ok(token_account.amount),
        Err(_) => {
            // 如果解析失败，可能是账户未初始化或其他问题
            msg!(
                "Warning: Failed to parse token account data for {}",
                account_info.key
            );
            Err(ProgramError::InvalidAccountData)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_program_test::*;
    use solana_sdk::{
        signature::{Keypair, Signer},
        transaction::Transaction,
        pubkey::Pubkey,
        system_program,
        instruction::{AccountMeta, Instruction},
    };
    use spl_token::{
        instruction::{initialize_account, initialize_mint, mint_to},
        state::Mint as TokenMint,
        id as token_program_id,
    };
    use tokio;

    fn id() -> Pubkey {
        let program_id = Pubkey::new_unique();
        program_id
    }

    async fn get_test_environment() -> (ProgramTestContext, Keypair, Pubkey) {
        let program_id = Pubkey::new_unique();

        let mut program_test = ProgramTest::new(
            "profit_protect",
            program_id,
            processor!(process_instruction),
        );

        program_test.add_program(
            "profit_protect",
            program_id,
            processor!(process_instruction),
        );

        let context = program_test.start_with_context().await;
        let payer = context.payer.insecure_clone();

        (context, payer, program_id)
    }

    async fn create_token_account(
        context: &mut ProgramTestContext,
        payer: &Keypair,
        mint: &Pubkey,
        owner: &Pubkey,
    ) -> (Keypair, Pubkey) {
        let account_keypair = Keypair::new();
        let account_pubkey = account_keypair.pubkey();

        let rent = context.banks_client.get_rent().await.unwrap();
        let account_balance = rent.minimum_balance(spl_token::state::Account::LEN);

        // Create account
        let create_account_ix = solana_sdk::system_instruction::create_account(
            &payer.pubkey(),
            &account_pubkey,
            account_balance,
            spl_token::state::Account::LEN as u64,
            &token_program_id(),
        );

        // Initialize account
        let init_account_ix = initialize_account(
            &token_program_id(),
            &account_pubkey,
            mint,
            owner,
        ).unwrap();

        let transaction = Transaction::new_signed_with_payer(
            &[create_account_ix, init_account_ix],
            Some(&payer.pubkey()),
            &[&payer, &account_keypair],
            context.last_blockhash,
        );

        context.banks_client.process_transaction(transaction).await.unwrap();

        (account_keypair, account_pubkey)
    }

    async fn create_mint(
        context: &mut ProgramTestContext,
        payer: &Keypair,
        mint_authority: &Pubkey,
    ) -> (Keypair, Pubkey) {
        let mint_keypair = Keypair::new();
        let mint_pubkey = mint_keypair.pubkey();

        let rent = context.banks_client.get_rent().await.unwrap();
        let mint_balance = rent.minimum_balance(spl_token::state::Mint::LEN);

        // Create mint account
        let create_mint_ix = solana_sdk::system_instruction::create_account(
            &payer.pubkey(),
            &mint_pubkey,
            mint_balance,
            spl_token::state::Mint::LEN as u64,
            &token_program_id(),
        );

        // Initialize mint
        let init_mint_ix = initialize_mint(
            &token_program_id(),
            &mint_pubkey,
            mint_authority,
            None,
            9, // decimals
        ).unwrap();

        let transaction = Transaction::new_signed_with_payer(
            &[create_mint_ix, init_mint_ix],
            Some(&payer.pubkey()),
            &[&payer, &mint_keypair],
            context.last_blockhash,
        );

        context.banks_client.process_transaction(transaction).await.unwrap();

        (mint_keypair, mint_pubkey)
    }

    async fn mint_tokens(
        context: &mut ProgramTestContext,
        payer: &Keypair,
        mint: &Pubkey,
        account: &Pubkey,
        amount: u64,
    ) {
        let mint_ix = mint_to(
            &token_program_id(),
            mint,
            account,
            &payer.pubkey(),
            &[&payer.pubkey()],
            amount,
        ).unwrap();

        let transaction = Transaction::new_signed_with_payer(
            &[mint_ix],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );

        context.banks_client.process_transaction(transaction).await.unwrap();
    }

    fn build_profit_check_instruction(
        program_id: &Pubkey,
        payer: &Pubkey,
        user_account: &Pubkey,
        recipient: &Pubkey,
        min_profit: u64,
        before_amount: u64,
    ) -> Instruction {
        let mut instruction_data = Vec::new();
        instruction_data.extend_from_slice(&min_profit.to_le_bytes());
        instruction_data.extend_from_slice(&before_amount.to_le_bytes());

        let accounts = vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(*user_account, false),
            AccountMeta::new(*recipient, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ];

        Instruction::new_with_bytes(*program_id, &instruction_data, accounts)
    }

    #[tokio::test]
    async fn test_native_sol_profit_check_success() {
        let (mut context, payer, program_id) = get_test_environment().await;

        let recipient = Keypair::new();
        let user_account = &payer.pubkey(); // Use payer's account as user account
        let recipient_pubkey = recipient.pubkey();

        // Fund recipient account to make it writable
        let transfer_ix = solana_sdk::system_instruction::transfer(
            &payer.pubkey(),
            &recipient_pubkey,
            1_000_000_000, // 1 SOL
        );

        let transaction = Transaction::new_signed_with_payer(
            &[transfer_ix],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );
        context.banks_client.process_transaction(transaction).await.unwrap();

        // Get current balance (before_amount) after funding recipient (accounting for transaction fees)
        let balance = context.banks_client.get_balance(*user_account).await.unwrap();
        let before_amount = balance - 10_000; // Slightly less to ensure positive profit
        let min_profit = 5_000; // Small profit threshold that should be met

        // Build instruction
        let instruction = build_profit_check_instruction(
            &program_id,
            &payer.pubkey(),
            user_account,
            &recipient_pubkey,
            min_profit,
            before_amount,
        );

        // Process transaction - should succeed since current balance >= before_amount
        let transaction = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );

        let result = context.banks_client.process_transaction(transaction).await;
        assert!(result.is_ok(), "Transaction should succeed when balance is sufficient");
    }

    #[tokio::test]
    async fn test_native_sol_profit_check_failure() {
        let (mut context, payer, program_id) = get_test_environment().await;

        let recipient = Keypair::new();
        let recipient_pubkey = recipient.pubkey();

        // Fund recipient account
        let transfer_ix = solana_sdk::system_instruction::transfer(
            &payer.pubkey(),
            &recipient_pubkey,
            1_000_000_000,
        );

        let transaction = Transaction::new_signed_with_payer(
            &[transfer_ix],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );
        context.banks_client.process_transaction(transaction).await.unwrap();

        let user_account = &payer.pubkey();
        let balance = context.banks_client.get_balance(*user_account).await.unwrap();

        // Set before_amount higher than current balance to simulate loss
        let before_amount = balance + 200_000_000; // Higher than current balance
        let min_profit = 100_000_000;

        // Build instruction
        let instruction = build_profit_check_instruction(
            &program_id,
            &payer.pubkey(),
            user_account,
            &recipient_pubkey,
            min_profit,
            before_amount,
        );

        // Process transaction - should fail since profit < min_profit
        let transaction = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );

        let result = context.banks_client.process_transaction(transaction).await;
        assert!(result.is_err(), "Transaction should fail when profit is insufficient");

        // Check error type
        let error = result.unwrap_err();
        assert!(error.to_string().contains("custom program error: 0x64"),
                "Should return NotEnoughProfit error (100 = 0x64)");
    }

    #[tokio::test]
    async fn test_spl_token_profit_check_success() {
        let (mut context, payer, program_id) = get_test_environment().await;

        let recipient = Keypair::new();
        let recipient_pubkey = recipient.pubkey();

        // Create mint and token accounts
        let (_, mint_pubkey) = create_mint(&mut context, &payer, &payer.pubkey()).await;
        let (_, user_token_account) = create_token_account(
            &mut context,
            &payer,
            &mint_pubkey,
            &payer.pubkey()
        ).await;

        // Mint tokens to user account
        let initial_amount = 2_000_000;
        mint_tokens(&mut context, &payer, &mint_pubkey, &user_token_account, initial_amount).await;

        // Fund recipient account
        let transfer_ix = solana_sdk::system_instruction::transfer(
            &payer.pubkey(),
            &recipient_pubkey,
            1_000_000_000,
        );

        let transaction = Transaction::new_signed_with_payer(
            &[transfer_ix],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );
        context.banks_client.process_transaction(transaction).await.unwrap();

        let before_amount: u64 = 1_000_000;
        let min_profit: u64 = 500_000;

        // Build instruction using token account
        let mut instruction_data = Vec::new();
        instruction_data.extend_from_slice(&min_profit.to_le_bytes());
        instruction_data.extend_from_slice(&before_amount.to_le_bytes());

        let accounts = vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(user_token_account, false),
            AccountMeta::new(recipient_pubkey, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ];

        let instruction = Instruction::new_with_bytes(program_id, &instruction_data, accounts);

        // Process transaction - should succeed
        let transaction = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );

        let result = context.banks_client.process_transaction(transaction).await;
        assert!(result.is_ok(), "Transaction should succeed for sufficient token balance");
    }

    #[tokio::test]
    async fn test_missing_signer_error() {
        let (mut context, payer, program_id) = get_test_environment().await;

        let recipient = Keypair::new();
        let recipient_pubkey = recipient.pubkey();

        // Fund recipient account
        let transfer_ix = solana_sdk::system_instruction::transfer(
            &payer.pubkey(),
            &recipient_pubkey,
            1_000_000_000,
        );

        let transaction = Transaction::new_signed_with_payer(
            &[transfer_ix],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );
        context.banks_client.process_transaction(transaction).await.unwrap();

        let user_account = &payer.pubkey();
        let balance = context.banks_client.get_balance(*user_account).await.unwrap();
        let before_amount = balance;
        let min_profit: u64 = 100_000_000;

        // Build instruction but set is_signer to false in AccountMeta
        let mut instruction_data = Vec::new();
        instruction_data.extend_from_slice(&min_profit.to_le_bytes());
        instruction_data.extend_from_slice(&before_amount.to_le_bytes());

        let accounts = vec![
            AccountMeta::new(payer.pubkey(), false), // NOT a signer
            AccountMeta::new(*user_account, false),
            AccountMeta::new(recipient_pubkey, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ];

        let instruction = Instruction::new_with_bytes(program_id, &instruction_data, accounts);

        // Process transaction - should fail because payer is not marked as signer
        let transaction = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&payer.pubkey()),
            &[&payer], // Actually signed, but AccountMeta says it's not a signer
            context.last_blockhash,
        );

        let result = context.banks_client.process_transaction(transaction).await;
        assert!(result.is_err(), "Transaction should fail when payer is not marked as signer");
    }

    #[tokio::test]
    async fn test_invalid_instruction_data() {
        let (mut context, payer, program_id) = get_test_environment().await;

        let recipient = Keypair::new();
        let recipient_pubkey = recipient.pubkey();

        // Fund recipient account
        let transfer_ix = solana_sdk::system_instruction::transfer(
            &payer.pubkey(),
            &recipient_pubkey,
            1_000_000_000,
        );

        let transaction = Transaction::new_signed_with_payer(
            &[transfer_ix],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );
        context.banks_client.process_transaction(transaction).await.unwrap();

        // Create instruction with invalid data (too short)
        let invalid_data = vec![1, 2, 3]; // Less than 16 bytes
        let accounts = vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(payer.pubkey(), false),
            AccountMeta::new(recipient_pubkey, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ];

        let instruction = Instruction::new_with_bytes(program_id, &invalid_data, accounts);

        let transaction = Transaction::new_signed_with_payer(
            &[instruction],
            Some(&payer.pubkey()),
            &[&payer],
            context.last_blockhash,
        );

        let result = context.banks_client.process_transaction(transaction).await;
        assert!(result.is_err(), "Transaction should fail with invalid instruction data");
    }
}
