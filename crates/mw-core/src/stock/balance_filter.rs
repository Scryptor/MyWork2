//! Один и тот же расчёт для списка, сортировки, количества страниц и подсветки карты.
//! Подзапросы используют индексы по stock_item_id. Из фильтра в выражения попадают только i64.
use mw_db::entity::stock_item;
use sea_orm::sea_query::{Condition, Expr, ExprTrait, SimpleExpr};

use super::{StockFilter, items::restock_condition};

const PLACED: &str =
    "COALESCE((SELECT SUM(p.quantity) FROM stock_places p WHERE p.stock_item_id=stock_items.id),0)";
const ASSIGNED: &str = "COALESCE((SELECT SUM(b.unplaced) FROM stock_balances b WHERE b.stock_item_id=stock_items.id),0)";
const KNOWN_CELLS: &str = "COALESCE((SELECT SUM(p.quantity) FROM stock_places p JOIN stock_racks r ON r.id=p.rack_id WHERE p.stock_item_id=stock_items.id AND r.service_point_id IS NOT NULL),0)";

fn local_column(id: i64, column: &'static str) -> String {
    format!(
        "(SELECT b.{column} FROM stock_balances b WHERE b.stock_item_id=stock_items.id AND b.service_point_id={id})"
    )
}

pub(super) fn quantity(point: Option<i64>) -> SimpleExpr {
    match point {
        None => Expr::col(stock_item::Column::Quantity),
        Some(0) => Expr::cust(format!(
            "(stock_items.quantity - {ASSIGNED} - {KNOWN_CELLS})"
        )),
        Some(id) => Expr::cust(format!(
            "(COALESCE({},0) + COALESCE((SELECT SUM(p.quantity) FROM stock_places p JOIN stock_racks r ON r.id=p.rack_id WHERE p.stock_item_id=stock_items.id AND r.service_point_id={id}),0))",
            local_column(id, "unplaced")
        )),
    }
}

fn loose(point: Option<i64>) -> SimpleExpr {
    match point {
        None => Expr::cust(format!("(stock_items.quantity - {PLACED})")),
        Some(0) => Expr::cust(format!("(stock_items.quantity - {PLACED} - {ASSIGNED})")),
        Some(id) => Expr::cust(format!("COALESCE({},0)", local_column(id, "unplaced"))),
    }
}

pub(super) fn condition(filter: &StockFilter) -> Condition {
    let point = filter.service_point_id;
    let mut cond = Condition::all();
    if filter.unplaced_only {
        cond = cond.add(loose(point).gt(0));
    }
    if filter.out_of_stock {
        cond = cond.add(quantity(point).eq(0));
    }
    if let Some(id) = point
        && !filter.unplaced_only
    {
        // Явная строка точки нужна и после продажи последней штуки, в том числе для «Докупить».
        let mut present = Condition::any().add(quantity(point).gt(0));
        if id != 0 {
            present = present.add(Expr::cust(local_column(id, "unplaced")).is_not_null());
        }
        cond = cond.add(present);
    }
    if filter.restock {
        match point {
            None => cond = cond.add(restock_condition()),
            Some(id) => {
                let threshold = Expr::cust(format!(
                    "COALESCE({},stock_items.restock_threshold)",
                    local_column(id, "restock_threshold")
                ));
                cond = cond.add(quantity(point).lt(threshold));
            }
        }
    }
    cond
}
