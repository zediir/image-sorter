import { defineConfig } from 'vite';
import laravel from 'laravel-vite-plugin';
import tailwindcss from '@tailwindcss/vite';
import vue from '@vitejs/plugin-vue';

export default defineConfig({
    plugins: [
        laravel({
            input: ['resources/css/app.css', 'resources/js/app.js'],
            refresh: ['resources/views/**'],
            // The Rust server uses HTTP by default.
            detectTls: false,
        }),
        tailwindcss(),
        vue(),
    ],
    server: {
        // The app writes to storage/ and Cargo to target/: neither is a change to the frontend.
        watch: { ignored: ['**/storage/**', '**/target/**'] },
    },
    test: {
        environment: 'jsdom',
        include: ['resources/js/**/*.test.js'],
        globals: true,
    },
});
