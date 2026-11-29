use askama::Template;
use chrono::NaiveDateTime;
use diesel::prelude::*;
use diesel::sql_query;
use diesel_async::RunQueryDsl;
use diesel_async::pg::AsyncPgConnection;
use diesel_async::pooled_connection::deadpool::Pool;
use uuid::Uuid;

use crate::models::components::product_reviews_v1::{
    ProductReviewsData, ProductReviewsV1Body, ReviewData, MAX_COMMENT_LEN, PAGE_SIZE,
};
use crate::models::components::order_detail_v1::ORDER_DELIVERED;
use crate::models::error::ServiceError;
use crate::models::db::RatingSummaryRow;
use crate::schema::{base_user, order_items, orders, product_variations, ratings};
use crate::utils::db::get_connection;

type DbPool = Pool<AsyncPgConnection>;

/// Las opiniones de un producto: el resumen (media y reparto de estrellas) y la
/// lista, de la más reciente a la más antigua.
///
/// Recibe la conexión: en la ficha es la misma que la del producto y la barra.
///
/// Son DOS consultas y no una: el resumen cuenta TODAS las opiniones y la lista
/// trae sólo las que se pintan. Meterlas en la misma repetiría la media en cada
/// fila, y es el número que más se lee de toda la sección.
///
/// Cuando algo falla se devuelve la sección vacía, no un error: la ficha del
/// producto tiene que seguir saliendo aunque las opiniones no se puedan leer.
pub async fn get_product_reviews_object(
    product_id: &Uuid,
    page: i64,
    user_id: Option<&Uuid>,
    connection: &mut AsyncPgConnection,
) -> ProductReviewsData {
    // La página llega de la URL, así que puede venir con cualquier cosa.
    let page = page.max(1);
    let logged = user_id.is_some();

    // Si la comprobación falla, no se enseña el formulario: el POST lo iba a
    // rechazar igual, y es mejor no ofrecer algo que no va a funcionar.
    let can_review = match user_id {
        Some(uid) => match has_purchased(uid, product_id, connection).await {
            Ok(b) => b,
            Err(e) => {
                tracing::error!(error = ?e, "could not check whether the user bought the product");
                false
            }
        },
        None => false,
    };

    // COUNT ... FILTER hace el reparto de estrellas en una pasada. AVG devuelve
    // NULL sin filas y numeric con ellas: el COALESCE y el ::float8 dejan
    // siempre un f64, que es lo que espera RatingSummaryRow.
    let summary: RatingSummaryRow = match sql_query(
        r#"
        SELECT
            COUNT(*)                                        AS total,
            COALESCE(AVG(rating_value), 0)::float8          AS average,
            COUNT(*) FILTER (WHERE rating_value = 1)        AS star_1,
            COUNT(*) FILTER (WHERE rating_value = 2)        AS star_2,
            COUNT(*) FILTER (WHERE rating_value = 3)        AS star_3,
            COUNT(*) FILTER (WHERE rating_value = 4)        AS star_4,
            COUNT(*) FILTER (WHERE rating_value = 5)        AS star_5
        FROM ratings
        WHERE product_id = $1;
    "#,
    )
    .bind::<diesel::sql_types::Uuid, _>(product_id)
    .get_result::<RatingSummaryRow>(connection)
    .await
    {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = ?e, "could not load the review summary");
            return ProductReviewsData::empty(*product_id, logged, can_review);
        }
    };

    // Sin opiniones no hace falta la segunda consulta.
    if summary.total == 0 {
        return ProductReviewsData::empty(*product_id, logged, can_review);
    }

    // El "ver más" repinta la sección entera, así que se piden TODAS las
    // opiniones hasta la página actual, no sólo las de esa página. Es un LIMIT
    // más grande, no una consulta más cara: el orden sale tal cual del índice
    // idx_ratings_product_created (product_id, created_at DESC) y por eso no se
    // añade ningún criterio de desempate, que obligaría a ordenar de verdad.
    let rows: Vec<(Uuid, ReviewRow)> = match ratings::table
        .inner_join(base_user::table)
        .filter(ratings::product_id.eq(product_id))
        .select((
            ratings::user_id,
            (
                ratings::id,
                base_user::username,
                ratings::rating_value,
                ratings::comment,
                ratings::created_at,
            ),
        ))
        .order(ratings::created_at.desc())
        .limit(page * PAGE_SIZE)
        .load(connection)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!(error = ?e, "could not load the product reviews");
            return ProductReviewsData::empty(*product_id, logged, can_review);
        }
    };

    // La propia suele venir ya en la lista. Solo se busca aparte si no está y
    // quedan opiniones sin pedir: puede estar en una de esas páginas, y el
    // formulario la necesita igual. Si falla, el formulario sale en blanco y el
    // UPSERT la corregiría de todas formas.
    let all_loaded = rows.len() as i64 >= summary.total;
    let listed = user_id.and_then(|uid| rows.iter().find(|(author_id, _)| author_id == uid));
    let my_review = match (user_id, listed) {
        (_, Some((_, row))) => Some(review_from_row(row.clone())),
        (Some(uid), None) if !all_loaded => match ratings::table
            .inner_join(base_user::table)
            .filter(ratings::product_id.eq(product_id))
            .filter(ratings::user_id.eq(uid))
            .select((
                ratings::id,
                base_user::username,
                ratings::rating_value,
                ratings::comment,
                ratings::created_at,
            ))
            .first::<ReviewRow>(connection)
            .await
            .optional()
        {
            Ok(row) => row.map(review_from_row),
            Err(e) => {
                tracing::error!(error = ?e, "could not load the user review");
                None
            }
        },
        _ => None,
    };

    let items: Vec<ReviewData> = rows.into_iter().map(|(_, row)| review_from_row(row)).collect();

    ProductReviewsData::from_db(*product_id, summary, items, page, logged, can_review, my_review)
}

/// Lo que devuelven las dos consultas de opiniones (la lista y la propia).
type ReviewRow = (Uuid, String, i16, Option<String>, NaiveDateTime);

fn review_from_row((id, author, rating_value, comment, created_at): ReviewRow) -> ReviewData {
    ReviewData {
        id,
        author,
        rating_value,
        comment,
        created_at,
    }
}

/// Render del cuerpo de la sección: lo que devuelven el "ver más" y el POST de
/// una opinión nueva.
pub async fn get_product_reviews_body_render(
    i18n: &crate::i18n::I18n,
    product_id: &Uuid,
    page: i64,
    user_id: Option<&Uuid>,
    pool: &DbPool,
) -> String {
    let data = match get_connection(pool).await {
        Ok(mut connection) => get_product_reviews_object(product_id, page, user_id, &mut connection).await,
        Err(e) => {
            tracing::error!(error = ?e, "could not get a connection for the reviews");
            ProductReviewsData::empty(*product_id, user_id.is_some(), false)
        }
    };
    ProductReviewsV1Body { reviews: data, i18n }.render().unwrap()
}

/// ¿Le ha llegado al usuario este producto? Es la regla para poder opinar:
/// alguna línea suya ENTREGADA (`order_items.status`, que va por línea porque
/// cada tienda envía lo suyo). La opinión es por producto y la línea va por
/// variación, de ahí el paso por `product_variations`.
async fn has_purchased(
    user_id: &Uuid,
    product_id: &Uuid,
    connection: &mut AsyncPgConnection,
) -> QueryResult<bool> {
    diesel::select(diesel::dsl::exists(
        order_items::table
            .inner_join(orders::table)
            .inner_join(product_variations::table)
            .filter(orders::user_id.eq(user_id))
            .filter(order_items::status.eq(ORDER_DELIVERED))
            .filter(product_variations::product_id.eq(product_id)),
    ))
    .get_result::<bool>(connection)
    .await
}

/// Guarda la opinión del usuario sobre un producto.
///
/// Es un UPSERT, no un INSERT: la decisión es "una opinión por usuario y
/// producto, editable", y el `uq_rating_user_product` de la tabla la impone. Sin
/// el ON CONFLICT, volver a opinar reventaría contra el UNIQUE en vez de
/// corregir lo que ya se dijo. El `updated_at` lo pone el trigger, que solo
/// salta en el UPDATE: una opinión nueva conserva `created_at = updated_at`.
pub async fn save_review(
    user_id: &Uuid,
    product_id: &Uuid,
    rating_value: i16,
    comment: Option<String>,
    pool: &DbPool,
) -> Result<(), ServiceError> {
    if !(1..=5).contains(&rating_value) {
        return Err(ServiceError::InvalidRating);
    }

    // Un comentario en blanco es "no he escrito nada", no una cadena vacía: la
    // tabla rechaza el texto vacío y la plantilla se salta el párrafo si es NULL.
    let comment = comment
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty());

    // Se cuenta en caracteres, no en bytes, igual que el char_length del CHECK.
    if let Some(text) = &comment {
        if text.chars().count() > MAX_COMMENT_LEN {
            return Err(ServiceError::CommentTooLong);
        }
    }

    let connection = &mut pool
        .get()
        .await
        .map_err(|e| ServiceError::InternalServerError(e.to_string()))?;

    // Que no salga el formulario no basta: el POST se puede hacer a mano.
    // Esto también cubre un producto inexistente, que nadie puede haber comprado.
    if !has_purchased(user_id, product_id, connection).await? {
        return Err(ServiceError::NotPurchased);
    }

    let result = diesel::insert_into(ratings::table)
        .values((
            ratings::id.eq(Uuid::new_v4()),
            ratings::product_id.eq(product_id),
            ratings::user_id.eq(user_id),
            ratings::rating_value.eq(rating_value),
            ratings::comment.eq(&comment),
        ))
        .on_conflict((ratings::product_id, ratings::user_id))
        .do_update()
        .set((
            ratings::rating_value.eq(rating_value),
            ratings::comment.eq(&comment),
        ))
        .execute(connection)
        .await;

    match result {
        Ok(_) => Ok(()),
        // Opinar sobre un producto que no existe. No se comprueba antes a
        // propósito: la FK ya lo sabe y así no hay una consulta de más en el
        // caso normal, que es que el producto exista.
        Err(diesel::result::Error::DatabaseError(
            diesel::result::DatabaseErrorKind::ForeignKeyViolation,
            _,
        )) => Err(ServiceError::ProductNotFound),
        Err(e) => {
            Err(ServiceError::InternalServerError(e.to_string()))
        }
    }
}

/// Borra la opinión del usuario sobre un producto. Borrado duro: no hay columna
/// de estado ni moderación.
///
/// El `user_id` va en el propio WHERE, y es eso lo que impide borrar la de
/// otro: no hay un id de opinión que se pueda cambiar a mano. Mismo truco que
/// `get_order_object`.
///
/// No borrar nada (ya estaba borrada: doble clic, otra pestaña) no es un error;
/// el resultado que el usuario quería ya se cumple.
pub async fn delete_review(
    user_id: &Uuid,
    product_id: &Uuid,
    pool: &DbPool,
) -> Result<(), ServiceError> {
    let connection = &mut pool
        .get()
        .await
        .map_err(|e| ServiceError::InternalServerError(e.to_string()))?;

    diesel::delete(
        ratings::table
            .filter(ratings::product_id.eq(product_id))
            .filter(ratings::user_id.eq(user_id)),
    )
    .execute(connection)
    .await?;

    Ok(())
}
