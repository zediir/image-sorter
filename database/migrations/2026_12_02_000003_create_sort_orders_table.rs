use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("sort_orders", |table| {
            table.id();
            table.foreign_id("image_folder_id").constrained().cascade_on_delete();
            table.string("filename1");
            table.string("filename2");
            table.boolean("is_greater");
            table.timestamps();

            table.unique(["image_folder_id", "filename1", "filename2"]);
        })
        .await
}
