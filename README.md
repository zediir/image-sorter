# image-sorter (Rust)

Rank a folder of images by repeatedly answering "which of these two is better". This is a
port of the PHP/Laravel image-sorter to [Laravel for Rust](https://laravel.com/rust/docs),
with the same Vue frontend.

```
cp .env.example .env && laravel key:generate
npm install && npm run build
laravel migrate
cargo run            # http://127.0.0.1:8000
```

To bring your votes over from the PHP app, run
`laravel images:import-php ../image-sorter/database/database.sqlite`.

To start a folder from the order of another one that shares some of its images (a subset, a
superset, or renamed copies), use "Import order from another folder…" on its page, or run
`laravel images:apply-order {from} {to}`. If the folder already has votes, you're asked before
merging, and its own votes win any conflict.

`AGENTS.md` explains how the app works.
