use crate::{Context, Method, Nancy};

/// Conditions may return a bool, or an explicit fallible decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConditionError;
impl std::fmt::Display for ConditionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("route condition failed")
    }
}
impl std::error::Error for ConditionError {}
/// Boolean or fallible route-condition decisions; error details stay private.
pub trait IntoCondition {
    fn into_condition(self) -> Result<bool, ConditionError>;
}
impl IntoCondition for bool {
    fn into_condition(self) -> Result<bool, ConditionError> {
        Ok(self)
    }
}
impl<E> IntoCondition for Result<bool, E> {
    fn into_condition(self) -> Result<bool, ConditionError> {
        self.map_err(|_| ConditionError)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteAmbiguity {
    pub method: Method,
    pub first_template: String,
    pub second_template: String,
}

impl Nancy {
    /// Add a GET route with a request-context condition.
    pub fn get_when<F, Args, P, R>(self, path: &str, condition: P, handler: F) -> Self
    where
        F: crate::RouteHandler<Args>,
        P: Fn(&Context<'_>) -> R + Send + Sync + 'static,
        R: IntoCondition,
    {
        self.route_when(Method::GET, path, condition, handler)
    }
    /// Conditions run before module factories/hooks; an error returns an empty 500.
    pub fn route_when<F, Args, P, R>(
        self,
        method: Method,
        path: &str,
        condition: P,
        handler: F,
    ) -> Self
    where
        F: crate::RouteHandler<Args>,
        P: Fn(&Context<'_>) -> R + Send + Sync + 'static,
        R: IntoCondition,
    {
        self.register_route(
            method,
            path,
            handler,
            Some(std::sync::Arc::new(move |ctx| {
                condition(ctx).into_condition()
            })),
        )
    }
    /// Potential equal-score/equivalent-shape ties, resolved deterministically.
    pub fn route_ambiguities(&self) -> Vec<RouteAmbiguity> {
        let mut result = Vec::new();
        for (index, (pattern, route)) in self.routes.entries.iter().enumerate() {
            for (other, candidate) in &self.routes.entries[index + 1..] {
                if route.description.method == candidate.description.method
                    && pattern.score == other.score
                    && pattern.shape == other.shape
                {
                    result.push(RouteAmbiguity {
                        method: route.description.method.clone(),
                        first_template: route.description.pattern.clone(),
                        second_template: candidate.description.pattern.clone(),
                    });
                }
            }
        }
        result
    }
}
