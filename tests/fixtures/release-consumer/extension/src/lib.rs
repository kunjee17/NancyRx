use nancyrx::{
    Context, Json, Nancy, ValidationContext, ValidationError, ValidationRegistrationError,
    ValidationResult, Validator, Validators,
};
#[derive(serde::Deserialize, serde::Serialize)]
pub struct Payload {
    pub name: String,
}
struct NonEmptyName;
impl Validator<Payload> for NonEmptyName {
    fn validate(&self, model: &Payload, _: &ValidationContext<'_>) -> ValidationResult {
        if model.name.trim().is_empty() {
            ValidationResult::new([ValidationError::new(
                "name",
                "required",
                "A name is required",
            )])
        } else {
            ValidationResult::default()
        }
    }
}
pub fn validators(base: Validators) -> Result<Validators, ValidationRegistrationError> {
    base.register("release.extension", NonEmptyName)
}
pub fn module() -> Nancy {
    Nancy::new("/extension")
        .named("release.extension")
        .get("/", || "external ready")
        .post("/payload", |ctx: &Context| {
            ctx.bind_validate::<Payload>().map(Json)
        })
}
