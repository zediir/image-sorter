use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("image_folders", |table| {
            table.id();
            table.string("path").unique();
            table.string("label");
            table.timestamps();
        })
        .await
}
