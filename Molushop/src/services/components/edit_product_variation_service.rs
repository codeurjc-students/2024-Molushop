use uuid::Uuid;
use diesel::result::Error;

use diesel_async::pooled_connection::deadpool::Pool;
use diesel_async::pg::AsyncPgConnection;
type DbPool = Pool<AsyncPgConnection>;

use crate::models::components::edit_product_variation_model::*;
use crate::services::price_service::{get_variation_discount, get_variation_price};
use crate::services::variation_service::{get_identifier_options_on, get_product_variation, get_variation_identifiers};
use crate::utils::db::get_connection;
use bigdecimal::BigDecimal;

//hacer un vec de variations
 
/// Los datos del editor de una variación, con una sola conexión. Puede no tener
/// precio todavía: el editor se abre igual, que es donde se le pone.
///
/// No comprueba propiedad: el handler llama antes a `can_edit_variation`.
pub async fn start(product_var_id:&Uuid, pool:&DbPool) -> Result<ProductVariationEdit,Error>{

    let connection = &mut get_connection(pool).await?;

    //primero obtener la variación //se va a obtener a partir del id de la variación directamente
    //va a ser editable por el usuario --> que el usuario
    let product_var = get_product_variation(product_var_id, connection).await?;
    //obtener los atributos del usuari    

    //obtener el vector  de Atributos:
    
    let attributes: Vec<Attribute> =
        crate::utils::db_json::parse_db_json(product_var.attributes, "attributes", product_var_id).unwrap_or_default();
    //obtener el nomrbe a partir de los valores del 
    let name = concatenate_attribute_values(&attributes);

    let general = General{
        //el nombre tiene que ser la combianción de atributos
        name,
        attributes,
        status : product_var.status,
        sku: product_var.sku.unwrap_or_default(),
    };
    //obtener el precio actual de la variación a partir de el id de la variación y de su moneda, en este caso EUR
    let currency = String::from("EUR");

    let price_base = get_variation_price(product_var_id, &currency, connection).await?;
    // Un fallo de la BD no es "sin oferta": el formulario saldría con la oferta
    // desactivada y, al guardar el precio, se borraría la que hay.
    let discount = get_variation_discount(product_var_id, 0, &currency, connection).await?;
    let sale_active = discount.is_some();
    let sale_price = discount.map_or_else(|| BigDecimal::from(0), |d| d.discount_value);

    let prices = Prices{
        actual_price: price_base.map(|p| p.price),
        sale_active,
        sale_price
    };

    let identifiers_base = get_variation_identifiers(product_var_id, connection).await?;
    //Ahora con esos identifiers --> hacer 
    let identifiers = identifiers_base
        .iter()
        .map(|a| Identifier{name:a.identifier.clone(),value:a.value.clone()})
        .collect();

    let name_options = get_identifier_options_on(connection).await?;

    let identifiers = Identifiers{
        identifiers,
        name_options
    };

    let stock = Stock{
        number: product_var.stock
    };

    let product_variation_edit = ProductVariationEdit{
        id: product_var_id.clone(),
        general,
        prices,
        stock,
        identifiers
    };

    Ok(product_variation_edit)
}
    
pub fn concatenate_attribute_values(attributes: &[Attribute]) -> String {
    attributes
        .iter()
        .map(|attr| attr.value.as_str())
        .collect::<Vec<&str>>()
        .join(" ")
}