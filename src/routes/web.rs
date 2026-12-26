use laravel::http::middleware::Timeout;
use laravel::prelude::*;

use crate::http::handlers::{
    folders, images, order_import_progress, order_imports, refinement_votes, vote_cancellations, votes,
};

pub fn routes(route: &mut Router) {
    route.get("/", folders::index);
    route.post("/folders", folders::store);
    route.get("/folders/{image_folder}", folders::show);

    route.post("/folders/{image_folder}/sort-order", votes::store);
    route.post("/folders/{image_folder}/refine-order", refinement_votes::store);
    route.post("/folders/{image_folder}/cancel", vote_cancellations::store);

    route.get("/folders/{image_folder}/order-imports", order_imports::index);
    // Comparing large folders means reading them in full, which outlasts the default 30 seconds...
    route
        .get("/folders/{image_folder}/order-imports/{source}", order_imports::show)
        .middleware(Timeout::none());
    route.get(
        "/folders/{image_folder}/order-imports/{source}/progress",
        order_import_progress::show,
    );
    route
        .post("/folders/{image_folder}/order-imports", order_imports::store)
        .middleware(Timeout::none());

    route.get("/folders/{image_folder}/image/{filename}", images::show);

    route.fallback(async || laravel::abort(404));
}
