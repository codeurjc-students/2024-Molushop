use actix_web::{web, HttpResponse,HttpRequest};
use crate::i18n::I18n;
use uuid::Uuid;

use diesel_async::pooled_connection::deadpool::Pool;
use diesel_async::pg::AsyncPgConnection;
type DbPool = Pool<AsyncPgConnection>;
use askama::Template;

use crate::models::pages_models::product_page_model::*;
use crate::routes::not_found::not_found_page;
use crate::services::components::{
    nav1_service::*,
    product_detail_principal_service::get_product_object,
    product_reviews_service::get_product_reviews_object
};
use crate::middleware::auth::SessionData;
use crate::services::components::login_base_service;
use crate::utils::db::get_connection;
use crate::middleware::auth::Auth;

pub fn config(cfg: &mut web::ServiceConfig) {
    cfg
        // En inglés es /en/producto/{id}: routes::config_routes la registra
        // también bajo /en (src/i18n.rs).
        .route(
            "/producto/{product_id}",
            web::get().to(get_product).wrap(Auth::new())
        );

}

/// El id llega como texto: uno mal escrito da la misma 404 de la ficha que un
/// producto que no existe (con `Path<Uuid>`, actix respondía un 404 en texto
/// plano con el error de parseo: "UUID parsing failed...").
async fn get_product(i18n: I18n, path: web::Path<String>, pool_data:web::Data<DbPool>,_req: HttpRequest,opt_session_data:Option<web::ReqData<SessionData>>)-> HttpResponse{
    let pool = pool_data.get_ref();
    let user_id_opt: Option<Uuid> = opt_session_data.map(|d| d.into_inner().id);

    // Una sola conexión para toda la ficha: producto, barra y opiniones. Se
    // suelta al salir del bloque, antes de pintar: la 404 saca la suya, y con
    // las dos a la vez se podría agotar el pool.
    let page_data = match Uuid::parse_str(&path.into_inner()) {
        Ok(product_id) => {
            let mut connection = match get_connection(pool).await {
                Ok(connection) => connection,
                Err(e) => {
                    tracing::error!(%product_id, error = ?e, "could not get a connection for the product page");
                    return HttpResponse::InternalServerError().finish();
                }
            };
            match get_product_object(&product_id, user_id_opt.as_ref(), &mut connection).await {
                Ok(Some(product_data)) => {
                    let nav = shop_nav_on(user_id_opt.as_ref(), &mut connection).await;
                    // Primera página de opiniones; el "ver más" pide las siguientes por HTMX.
                    let reviews = get_product_reviews_object(&product_id, 1, user_id_opt.as_ref(), &mut connection).await;
                    Some((product_data, nav, reviews))
                }
                Ok(None) => None,
                Err(_) => return HttpResponse::InternalServerError().finish(),
            }
        }
        Err(_) => None,
    };
    // No está a la venta (no existe, desactivado o tienda inactiva) o el id no es válido
    let Some((product_data, (user_logged, nav1), reviews)) = page_data else {
        return not_found_page(
            i18n,
            "product-notfound-page-title",
            "product-notfound-title",
            "product-notfound-text",
            user_id_opt.as_ref(),
            pool
        ).await;
    };

    let home_render = ProductPage{
        user_logged,    
        page_name:format!("{} | Molushop", product_data.name),
        nav1,
        login_base_data: login_base_service::get_login_base_model_data(),
        i18n: i18n,
        product_data,
        reviews,
    }.render().unwrap();

    HttpResponse::Ok().body(home_render)

}   