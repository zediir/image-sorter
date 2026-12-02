use laravel::prelude::*;

use crate::http::handlers::{folders, images, refinement_votes, vote_cancellations, votes};

pub fn routes(route: &mut Router) {
    route.get("/", folders::index);
    route.post("/folders", folders::store);
    route.get("/folders/{image_folder}", folders::show);

    route.post("/folders/{image_folder}/sort-order", votes::store);
    route.post("/folders/{image_folder}/refine-order", refinement_votes::store);
    route.post("/folders/{image_folder}/cancel", vote_cancellations::store);

    route.get("/folders/{image_folder}/image/{filename}", images::show);

    route.fallback(async || laravel::abort(404));
}
