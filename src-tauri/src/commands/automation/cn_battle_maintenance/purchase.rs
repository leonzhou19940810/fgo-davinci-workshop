//! Pure purchase limits and durable, single-submit exchange transaction.
use super::{MaintenancePhase, MaintenanceTask, PurchaseQuote, ShopQuote, SubmitFailure};

pub(super) fn purchase_quantity(state: &MaintenanceTask, shop: &ShopQuote) -> Result<u32, String> {
    if shop.capacity != 9 || shop.owned > shop.capacity || shop.unit_cost == 0 {
        return Err("风暴罐持有上限或价格无法核对".into());
    }
    if state.per_run_pods == 0
        || state.summary.remaining_runs == Some(0)
        || shop.owned >= state.per_run_pods
    {
        return Ok(0);
    }
    if shop.owned > 0 {
        return Err(
            "风暴罐尚有库存，但不足下一场所需数量；仅在库存为零时自动补购，请核对配置".into(),
        );
    }
    let needed = state
        .summary
        .remaining_runs
        .map(|r| u64::from(r) * u64::from(state.per_run_pods))
        .unwrap_or(u64::from(shop.capacity));
    let amount = u64::from(shop.capacity - shop.owned)
        .min(needed.saturating_sub(u64::from(shop.owned)))
        .min(u64::from(shop.remaining))
        .min(u64::from(shop.max_quantity))
        .min(u64::from(
            state
                .summary
                .purchase_limit
                .saturating_sub(state.summary.purchased),
        ))
        .min(
            state
                .summary
                .mana_prism_limit
                .saturating_sub(state.summary.mana_prisms_spent)
                / u64::from(shop.unit_cost),
        )
        .min(shop.mana_prisms / u64::from(shop.unit_cost));
    if amount == 0 && shop.owned < state.per_run_pods {
        return Err("商店余量、魔力棱镜或本次购买预算不足，已暂停续刷".into());
    }
    if u64::from(shop.owned) + amount < u64::from(state.per_run_pods) {
        return Err("本次预算不足以补齐下一场风暴罐，未购买".into());
    }
    Ok(amount as u32)
}

pub(super) trait ShopGame {
    fn read(&mut self) -> Result<ShopQuote, String>;
    fn prepare(&mut self, quantity: u32) -> Result<PurchaseQuote, String>;
    fn confirm(&mut self, quote: &PurchaseQuote) -> Result<(), SubmitFailure>;
    fn verified(&mut self, quote: &PurchaseQuote) -> Result<bool, String>;
    fn exit(&mut self) -> Result<(), String>;
    fn check(&self) -> Result<(), String>;
}
pub(super) fn transact(
    state: &mut MaintenanceTask,
    game: &mut impl ShopGame,
    persist: &mut impl FnMut(&MaintenanceTask) -> Result<(), String>,
) -> Result<(), String> {
    game.check()?;
    if state.summary.phase == MaintenancePhase::Submitted || state.purchase.is_some() {
        let receipt = state
            .purchase
            .clone()
            .ok_or("缺少购买核对记录，不能自动重买")?;
        if !game.verified(&receipt)? {
            return Err("上次交换已提交，尚未确认到账；只核对结果，不重复购买".into());
        }
        state.summary.purchased = state
            .summary
            .purchased
            .checked_add(receipt.quantity)
            .ok_or("购买计数溢出")?;
        state.summary.mana_prisms_spent = state
            .summary
            .mana_prisms_spent
            .checked_add(receipt.total_cost)
            .ok_or("购买预算溢出")?;
        state.purchase = None;
        state.summary.needs_verification = false;
        state.summary.phase = MaintenancePhase::Returning;
        persist(state)?;
    }
    if state.summary.phase != MaintenancePhase::Returning {
        let shop = game.read()?;
        game.check()?;
        let quantity = purchase_quantity(state, &shop)?;
        if quantity > 0 {
            let quote = game.prepare(quantity)?;
            if quote.quantity != quantity
                || quote.total_cost != u64::from(quantity) * u64::from(quote.shop.unit_cost)
                || quote.shop.owned != shop.owned
                || quote.shop.remaining != shop.remaining
                || quote.shop.unit_cost != shop.unit_cost
                || quote.shop.mana_prisms != shop.mana_prisms
                || purchase_quantity(state, &quote.shop)? < quantity
            {
                return Err("商品、价格或数量已变化，未提交交换".into());
            }
            game.check()?;
            state.purchase = Some(quote.clone());
            state.summary.phase = MaintenancePhase::Submitted;
            state.summary.needs_verification = true;
            state.summary.message = "已记录本次交换，正在核对到账".into();
            persist(state)?;
            match game.confirm(&quote) {
                Ok(()) => {}
                Err(SubmitFailure::BeforeSend(e)) => {
                    state.purchase = None;
                    state.summary.needs_verification = false;
                    state.summary.phase = MaintenancePhase::RestockPending;
                    persist(state)?;
                    return Err(e);
                }
                Err(SubmitFailure::AfterSend(e)) => return Err(e),
            }
            if !game.verified(&quote)? {
                return Err("交换结果未能核对，已保留回执；不会自动再次购买".into());
            }
            state.summary.purchased = state
                .summary
                .purchased
                .checked_add(quantity)
                .ok_or("购买计数溢出")?;
            state.summary.mana_prisms_spent = state
                .summary
                .mana_prisms_spent
                .checked_add(quote.total_cost)
                .ok_or("购买预算溢出")?;
            state.purchase = None;
            state.summary.needs_verification = false;
        }
        state.summary.phase = MaintenancePhase::Returning;
        state.summary.message = "补给已核对，正在返回原关卡".into();
        persist(state)?;
    }
    game.check()?;
    game.exit()
}
