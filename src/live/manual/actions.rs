use std::collections::BTreeSet;
use chrono::Utc;
use crate::cli::InputReader;
use crate::live::{BingxAccountConfig, BingxClient, ClientOrderIdGenerator};
use super::network::NetworkMode;
use super::validation::{
    compute_rounded_qty, format_order_summary, parse_leverage, parse_positive_finite,
    parse_trigger_spec, prompt_confirmation, resolve_sl_price, resolve_tp_price, OrderSummary,
    SizingInput, TradeSide,
};

pub struct ManualActions;

impl ManualActions {
    fn ensure_network_guard(account: &BingxAccountConfig, mode: NetworkMode) -> Result<(), String> {
        if !account.enabled {
            return Err(format!("Cuenta ID {} ({}) deshabilitada.", account.id, account.name));
        }
        if account.is_vst != mode.is_vst() {
            return Err(format!(
                "Aislamiento de red violado: cuenta ID {} ({}) no pertenece a {}.",
                account.id,
                account.name,
                mode.label()
            ));
        }
        Ok(())
    }

    pub async fn show_balance(
        client: &BingxClient,
        account: &BingxAccountConfig,
        mode: NetworkMode,
    ) -> Result<(), String> {
        Self::ensure_network_guard(account, mode)?;
        let info = client.get_balance(account).await?;
        println!("\n--- BALANCE DE CUENTA ({}) ---", mode.label());
        println!("  Cuenta           : [ID {}] {}", account.id, info.name);
        println!("  Endpoint         : {}", mode.base_url());
        println!("  Balance          : {:.4} USDT", info.balance);
        println!("  Equity           : {:.4} USDT", info.equity);
        println!("  Margen Disponible: {:.4} USDT", info.available_margin);
        Ok(())
    }

    pub async fn show_open_positions(
        client: &BingxClient,
        account: &BingxAccountConfig,
        mode: NetworkMode,
    ) -> Result<(), String> {
        Self::ensure_network_guard(account, mode)?;
        let positions = client.fetch_positions(account, None).await?;
        println!("\n--- POSICIONES ABIERTAS ({}) ---", mode.label());
        if positions.is_empty() {
            println!("  (No hay posiciones abiertas)");
            return Ok(());
        }
        for (idx, pos) in positions.iter().enumerate() {
            let notional = pos.position_amt * pos.avg_price;
            println!(
                "  [{}] {} {} | Qty: {} | AvgPrice: {:.4} | Notional: {:.2} USDT | uPnL: {:+.4} USDT",
                idx + 1,
                pos.symbol,
                pos.position_side,
                pos.position_amt,
                pos.avg_price,
                notional,
                pos.unrealized_profit
            );
        }
        Ok(())
    }

    pub async fn show_open_orders(
        client: &BingxClient,
        account: &BingxAccountConfig,
        mode: NetworkMode,
    ) -> Result<(), String> {
        Self::ensure_network_guard(account, mode)?;
        let orders = client.fetch_open_orders(account, None).await?;
        println!("\n--- ÓRDENES ABIERTAS ({}) ---", mode.label());
        if orders.is_empty() {
            println!("  (No hay órdenes abiertas)");
            return Ok(());
        }
        for (idx, ord) in orders.iter().enumerate() {
            println!(
                "  [{}] ID: {} | {} | {} | {} ({}) | Qty: {} | Price: {:.4} | Stop: {:.4} | Status: {} | CID: {}",
                idx + 1,
                ord.order_id,
                ord.symbol,
                ord.order_type,
                ord.side,
                ord.position_side,
                ord.orig_qty,
                ord.price,
                ord.stop_price,
                ord.status,
                ord.client_order_id
            );
        }
        Ok(())
    }

    pub async fn open_market_order(
        client: &BingxClient,
        account: &BingxAccountConfig,
        mode: NetworkMode,
    ) -> Result<(), String> {
        Self::ensure_network_guard(account, mode)?;
        let raw_symbol =
            InputReader::read_with_default("Símbolo", "BTC-USDT".to_string());
        let symbol = BingxClient::normalize_symbol(&raw_symbol);
        if symbol.is_empty() {
            return Err("El símbolo no puede estar vacío.".to_string());
        }

        print!("Lado (LONG / SHORT): ");
        let side = TradeSide::parse(&InputReader::read_line())?;

        println!("Tipo de tamaño: [1] Cantidad (qty)  [2] Notional (USDT)");
        let sizing_mode = InputReader::read_with_default("Modo tamaño [1-2]", 2_u8);
        let sizing = match sizing_mode {
            1 => {
                print!("Cantidad ({}): ", symbol);
                let qty = parse_positive_finite(&InputReader::read_line(), "Cantidad")?;
                SizingInput::Qty(qty)
            }
            2 => {
                print!("Notional en USDT: ");
                let notional =
                    parse_positive_finite(&InputReader::read_line(), "Notional USDT")?;
                SizingInput::NotionalUsdt(notional)
            }
            _ => return Err("Modo de tamaño inválido. Usa 1 o 2.".to_string()),
        };

        print!("Apalancamiento (x) [Enter = {}x]: ", account.leverage);
        let lev_raw = InputReader::read_line();
        let leverage = if lev_raw.is_empty() {
            account.leverage.max(1)
        } else {
            parse_leverage(&lev_raw)?
        };

        let mark_price = client.fetch_mark_price(mode.is_vst(), &symbol).await?;
        let (qty_prec, price_prec) = client
            .fetch_symbol_precision_env(mode.is_vst(), &symbol)
            .await;
        let (qty, notional) = compute_rounded_qty(sizing, mark_price, qty_prec)?;
        println!(
            "Mark price {}: {:.4} | Qty redondeada ({} dec): {}",
            symbol, mark_price, qty_prec, qty
        );

        print!("Stop Loss (precio o % distancia, Enter para omitir): ");
        let sl_spec = parse_trigger_spec(&InputReader::read_line(), "Stop Loss")?;
        let sl = match sl_spec {
            Some(spec) => Some(resolve_sl_price(spec, side, mark_price, price_prec)?),
            None => None,
        };

        print!("Take Profit (precio o % distancia, Enter para omitir): ");
        let tp_spec = parse_trigger_spec(&InputReader::read_line(), "Take Profit")?;
        let tp = match tp_spec {
            Some(spec) => Some(resolve_tp_price(spec, side, mark_price, price_prec)?),
            None => None,
        };

        let summary = OrderSummary {
            mode,
            action_label: format!("ABRIR MARKET ({}x)", leverage),
            symbol: symbol.clone(),
            side: format!("{} / {}", side.entry_order_side(), side.position_side_str()),
            qty,
            notional,
            stop_loss: sl,
            take_profit: tp,
        };
        println!("\n{}", format_order_summary(&summary));

        if !prompt_confirmation(mode) {
            println!("Operación cancelada.");
            return Ok(());
        }

        if let Err(e) = client.ensure_hedge_mode(account).await {
            eprintln!("Aviso ensure_hedge_mode: {}", e);
        }
        client
            .set_leverage(account, &symbol, side.position_side_str(), leverage)
            .await?;

        let action_tag = if side == TradeSide::Long { "OL" } else { "OS" };
        let cid = ClientOrderIdGenerator::generate(
            "MAN",
            Utc::now().timestamp_millis(),
            action_tag,
            account.id,
        );
        let res = client
            .open_market_order(
                account,
                &symbol,
                side.entry_order_side(),
                side.position_side_str(),
                qty,
                &cid,
                sl,
                tp,
            )
            .await?;
        println!("Orden ejecutada: {:?}", res);
        Ok(())
    }

    pub async fn close_single_position(
        client: &BingxClient,
        account: &BingxAccountConfig,
        mode: NetworkMode,
    ) -> Result<(), String> {
        Self::ensure_network_guard(account, mode)?;
        let positions = client.fetch_positions(account, None).await?;
        if positions.is_empty() {
            println!("\nNo hay posiciones abiertas para cerrar.");
            return Ok(());
        }

        println!("\n--- POSICIONES ABIERTAS ({}) ---", mode.label());
        for (idx, pos) in positions.iter().enumerate() {
            println!(
                "  [{}] {} {} | Qty: {} | AvgPrice: {:.4} | uPnL: {:+.4} USDT",
                idx + 1,
                pos.symbol,
                pos.position_side,
                pos.position_amt,
                pos.avg_price,
                pos.unrealized_profit
            );
        }
        print!("Selecciona posición [1-{}] (0 para cancelar): ", positions.len());
        let sel_str = InputReader::read_line();
        if sel_str == "0" || sel_str.is_empty() {
            println!("Operación cancelada.");
            return Ok(());
        }
        let idx = sel_str
            .parse::<usize>()
            .map_err(|_| "Índice de posición inválido.".to_string())?;
        if idx == 0 || idx > positions.len() {
            return Err(format!("Índice fuera de rango (1..={}).", positions.len()));
        }
        let pos = &positions[idx - 1];
        let side = TradeSide::parse(&pos.position_side)?;

        print!(
            "Cantidad a cerrar [Enter para total: {}]: ",
            pos.position_amt
        );
        let qty_line = InputReader::read_line();
        let raw_qty = if qty_line.is_empty() {
            pos.position_amt
        } else {
            let parsed = parse_positive_finite(&qty_line, "Cantidad a cerrar")?;
            if parsed > pos.position_amt + 1e-12 {
                return Err(format!(
                    "La cantidad ({}) supera la posición abierta ({}).",
                    parsed, pos.position_amt
                ));
            }
            parsed.min(pos.position_amt)
        };

        let mark_price = client
            .fetch_mark_price(mode.is_vst(), &pos.symbol)
            .await
            .unwrap_or(pos.avg_price);
        let (qty_prec, _) = client
            .fetch_symbol_precision_env(mode.is_vst(), &pos.symbol)
            .await;
        let (qty, notional) =
            compute_rounded_qty(SizingInput::Qty(raw_qty), mark_price, qty_prec)?;
        let qty = qty.min(pos.position_amt);

        let summary = OrderSummary {
            mode,
            action_label: "CERRAR POSICIÓN".to_string(),
            symbol: pos.symbol.clone(),
            side: format!("{} / {}", side.close_order_side(), side.position_side_str()),
            qty,
            notional,
            stop_loss: None,
            take_profit: None,
        };
        println!("\n{}", format_order_summary(&summary));

        if !prompt_confirmation(mode) {
            println!("Operación cancelada.");
            return Ok(());
        }

        let cid = ClientOrderIdGenerator::generate(
            "MAN",
            Utc::now().timestamp_millis(),
            "CL",
            account.id,
        );
        let res = client
            .open_market_order(
                account,
                &pos.symbol,
                side.close_order_side(),
                side.position_side_str(),
                qty,
                &cid,
                None,
                None,
            )
            .await?;
        println!("Cierre ejecutado: {:?}", res);
        Ok(())
    }

    pub async fn close_all_positions(
        client: &BingxClient,
        account: &BingxAccountConfig,
        mode: NetworkMode,
    ) -> Result<(), String> {
        Self::ensure_network_guard(account, mode)?;
        let positions = client.fetch_positions(account, None).await?;
        let open_orders = client.fetch_open_orders(account, None).await?;

        if positions.is_empty() && open_orders.is_empty() {
            println!("\nNo hay posiciones ni órdenes abiertas.");
            return Ok(());
        }

        let mut total_qty = 0.0;
        let mut total_notional = 0.0;
        println!("\n--- RESUMEN CIERRE TOTAL ({}) ---", mode.label());
        println!("  Órdenes abiertas a cancelar: {}", open_orders.len());
        for pos in &positions {
            let not = pos.position_amt * pos.avg_price;
            total_qty += pos.position_amt;
            total_notional += not;
            println!(
                "  Posición: {} {} | Qty: {} | Est. Notional: {:.2} USDT",
                pos.symbol, pos.position_side, pos.position_amt, not
            );
        }

        let summary = OrderSummary {
            mode,
            action_label: format!(
                "CERRAR TODAS ({} pos) + CANCELAR {} ÓRDENES",
                positions.len(),
                open_orders.len()
            ),
            symbol: "ALL".to_string(),
            side: "CLOSE ALL".to_string(),
            qty: total_qty,
            notional: total_notional,
            stop_loss: None,
            take_profit: None,
        };
        println!("\n{}", format_order_summary(&summary));

        if !prompt_confirmation(mode) {
            println!("Operación cancelada.");
            return Ok(());
        }

        let mut symbols = BTreeSet::new();
        for pos in &positions {
            symbols.insert(BingxClient::normalize_symbol(&pos.symbol));
        }
        for ord in &open_orders {
            symbols.insert(BingxClient::normalize_symbol(&ord.symbol));
        }

        for sym in &symbols {
            let cancelled = client.cancel_all_open_orders(account, sym).await?;
            if !cancelled.is_empty() {
                println!("Canceladas {} orden(es) en {}", cancelled.len(), sym);
            }
        }

        let base_ts = Utc::now().timestamp_millis();
        for (idx, pos) in positions.iter().enumerate() {
            let qty = pos.position_amt.abs();
            if qty <= 0.0 {
                continue;
            }
            let side = TradeSide::parse(&pos.position_side)?;
            let action = format!("CA{}", idx);
            let cid = ClientOrderIdGenerator::generate("MAN", base_ts + idx as i64, &action, account.id);
            let res = client
                .open_market_order(
                    account,
                    &pos.symbol,
                    side.close_order_side(),
                    side.position_side_str(),
                    qty,
                    &cid,
                    None,
                    None,
                )
                .await?;
            println!(
                "Cerrada {} {} qty={}: {:?}",
                pos.symbol, pos.position_side, qty, res
            );
        }
        Ok(())
    }

    pub async fn cancel_symbol_orders(
        client: &BingxClient,
        account: &BingxAccountConfig,
        mode: NetworkMode,
    ) -> Result<(), String> {
        Self::ensure_network_guard(account, mode)?;
        let raw_symbol =
            InputReader::read_with_default("Símbolo", "BTC-USDT".to_string());
        let symbol = BingxClient::normalize_symbol(&raw_symbol);
        if symbol.is_empty() {
            return Err("El símbolo no puede estar vacío.".to_string());
        }

        let open_orders = client.fetch_open_orders(account, Some(&symbol)).await?;
        if open_orders.is_empty() {
            println!("\nNo hay órdenes abiertas para {}.", symbol);
            return Ok(());
        }

        println!(
            "\nSe cancelarán {} orden(es) abierta(s) en {} ({}).",
            open_orders.len(),
            symbol,
            mode.label()
        );
        if !prompt_confirmation(mode) {
            println!("Operación cancelada.");
            return Ok(());
        }

        let cancelled = client.cancel_all_open_orders(account, &symbol).await?;
        println!(
            "Canceladas {} orden(es) en {}: {:?}",
            cancelled.len(),
            symbol,
            cancelled
        );
        Ok(())
    }
}
