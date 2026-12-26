use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("imported_ranks", |table| {
            table.id();
            table.foreign_id("image_folder_id").constrained().cascade_on_delete();
            table.big_integer("import_number");
            table.string("filename");
            table.big_integer("rank");
            table.timestamps();

            table.unique(["image_folder_id", "import_number", "filename"]);
        })
        .await
}
