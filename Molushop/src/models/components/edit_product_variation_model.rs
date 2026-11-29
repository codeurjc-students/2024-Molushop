use askama::Template;

use serde::{Serialize, Deserialize};
use uuid::Uuid;
use bigdecimal::BigDecimal;

#[derive(Template,Clone,Debug)]
#[template(path = "components/edit_product_variation/templates/edit_product_variation.html")]
pub struct EditProductVariation{
    pub variation: ProductVariationEdit,
    pub routes_edit_product: &'static Routes,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Routes{
    pub edit_general: &'static str,
    pub edit_price: &'static str,
    pub edit_stock: &'static str,
    pub new_identifier: &'static str,
    pub edit_identifiers: &'static str,
    pub warning: &'static str,
    pub delete_identifier: &'static str,
    pub sku_check: &'static str,
}

/// El aviso bajo el campo SKU mientras se escribe (pestaña General): vacío si
/// se puede guardar.
#[derive(Template)]
#[template(path = "components/edit_product_variation/templates/sku_check.html")]
pub struct SkuCheck {
    pub problem: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ProductVariationEdit{
    pub id: Uuid,
    pub general: General,
    pub prices: Prices,
    pub stock: Stock,
    pub identifiers: Identifiers,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Stock{
    pub number:i32
    //images
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct General{
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub status: i16,
    /// Vacío si no tiene.
    pub sku: String,
    //images
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Attribute{
    pub name:String,
    pub value:String
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Prices{
    /// `None` si todavía no tiene precio: el campo sale vacío, no a 0, para que
    /// guardar sin escribir nada no la ponga a 0 €.
    pub actual_price: Option<BigDecimal>,
    pub sale_active: bool,
    pub sale_price: BigDecimal,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Identifiers{
    pub identifiers: Vec<Identifier>,
    pub name_options:Vec<String>
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Identifier{
    pub name: String,
    pub value: String,
}

#[derive(Serialize,Deserialize,Debug,Clone)]
pub struct PriceForm{
    pub regular: String,
    pub discount_active: String,
    pub discount: String,
    pub option: String,
}

#[derive(Serialize,Deserialize,Debug,Clone)]
pub struct PriceData{
    pub regular: BigDecimal,
    pub discount_active: bool,
    pub discount: BigDecimal,
    pub option: i16,
}

#[derive(Serialize,Deserialize,Debug,Clone)]
pub struct StockForm{
    pub stock: String
}
//hacer un impl a PriceData

#[cfg(test)]
mod tests {
    use super::*;

    /// El `<input>` del precio tal como sale en el editor.
    fn price_input(actual_price: Option<BigDecimal>) -> String {
        let html = EditProductVariation {
            variation: ProductVariationEdit {
                id: Uuid::new_v4(),
                general: General { name: String::new(), attributes: vec![], status: 0, sku: String::new() },
                prices: Prices { actual_price, sale_active: false, sale_price: BigDecimal::from(0) },
                stock: Stock { number: 3 },
                identifiers: Identifiers { identifiers: vec![], name_options: vec![] },
            },
            routes_edit_product: &crate::controllers::components::edit_product_variation_controller::ROUTES,
        }
        .render()
        .unwrap();
        let name = html.find("name=\"regular\"").unwrap();
        let start = html[..name].rfind('<').unwrap();
        let end = name + html[name..].find('>').unwrap();
        html[start..=end].to_string()
    }

    /// Vacío y obligatorio: ni 0 ni "None".
    #[test]
    fn variation_without_price_has_an_empty_required_price() {
        let input = price_input(None);
        assert!(input.contains("value=\"\""), "{input}");
        assert!(input.contains("required"), "{input}");
    }

    #[test]
    fn variation_with_price_shows_it() {
        let input = price_input(Some("12.50".parse().unwrap()));
        assert!(input.contains("value=\"12.50\""), "{input}");
    }
}
