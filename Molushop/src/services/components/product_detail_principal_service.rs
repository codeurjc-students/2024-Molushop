use crate::models::components::product_detail_principal_model::*;
use diesel_async::pg::AsyncPgConnection;
use uuid::Uuid;
use crate::services::product_service::get_product_for_page;

/// `Ok(None)` si el producto no está a la venta: no existe, no está activo o
/// su tienda no está activa (la consulta no devuelve fila). La ruta responde
/// entonces 404 con la página de "no disponible".
pub async fn get_product_object(product_id:&Uuid,user_id:Option<&Uuid>,connection:&mut AsyncPgConnection) -> Result<Option<ProductDetailPrincipalData>, diesel::result::Error>{
    match get_product_for_page(product_id,user_id,connection).await {
        Ok(product) => Ok(Some(ProductDetailPrincipalData::from(product))),
        Err(diesel::result::Error::NotFound) => Ok(None),
        Err(e) => {
            tracing::error!(%product_id, error = ?e, "could not load the product page");
            Err(e)
        }
    }
}