use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("image_folders", |table| {
            table.id();
            table.string("path").unique();
            table.string("label");
            table.timestamps();
        })
        .await
}
