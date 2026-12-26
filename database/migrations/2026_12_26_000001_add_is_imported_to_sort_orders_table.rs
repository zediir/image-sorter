use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("sort_orders", |table| {
            table.boolean("is_imported").default(false);
        })
        .await
}
