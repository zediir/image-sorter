use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("image_folder_files", |table| {
            table.id();
            table.foreign_id("image_folder_id").constrained().cascade_on_delete();
            table.string("filename");
            table.timestamps();

            table.unique(["image_folder_id", "filename"]);
        })
        .await
}
