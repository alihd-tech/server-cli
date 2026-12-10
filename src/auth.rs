use crate::{api::ApiClient, config::ServerContext, credentials::Tokens};
use anyhow::{bail, Context as _, Result};
use dialoguer::{Input, Password};
use serde_json::{json, Value};
use zeroize::Zeroizing;

pub async fn login(
    context_name: &str,
    context: &ServerContext,
    email: Option<String>,
) -> Result<Value> {
    let email = match email {
        Some(value) if !value.trim().is_empty() => value.trim().to_owned(),
        _ => Input::<String>::new()
            .with_prompt("Account email")
            .interact_text()
            .context("Could not read the account email")?,
    };
    let password = Zeroizing::new(
        Password::new()
            .with_prompt("Password")
            .interact()
            .context("Could not read the password")?,
    );

    let mut client = ApiClient::new(context_name, context)?;
    let mut response = client
        .post_public(
            "/auth/login",
            json!({ "email": email, "password": password.as_str() }),
        )
        .await?;

    if response
        .pointer("/data/mfaRequired")
        .and_then(Value::as_bool)
        == Some(true)
    {
        let code = Input::<String>::new()
            .with_prompt("Authenticator verification code")
            .interact_text()
            .context("Could not read the authenticator code")?;
        response = client
            .post_public(
                "/auth/login",
                json!({
                    "email": email,
                    "password": password.as_str(),
                    "verificationCode": code.trim()
                }),
            )
            .await?;
    }

    let data = response
        .get("data")
        .cloned()
        .context("The API did not return a login response")?;
    if data.get("mfaRequired").and_then(Value::as_bool) == Some(true) {
        bail!("Multi-factor authentication is still required. Check the verification code and try again.");
    }

    let tokens: Tokens = serde_json::from_value(data.clone())
        .context("The API returned an invalid login response")?;
    client.set_tokens(tokens)?;

    Ok(data
        .get("user")
        .cloned()
        .unwrap_or_else(|| json!({ "email": email })))
}

pub async fn status(context_name: &str, context: &ServerContext) -> Result<Value> {
    let mut client = ApiClient::new(context_name, context)?;
    if !client.is_authenticated() {
        bail!("Not signed in. Run serveros init for first-time setup or serveros auth login to sign in again.");
    }
    client.get("/auth/profile").await
}

pub async fn logout(context_name: &str, context: &ServerContext) -> Result<()> {
    let mut client = ApiClient::new(context_name, context)?;
    if !client.is_authenticated() {
        bail!("There is no saved session for this panel.");
    }

    // A profile read refreshes an expired access token before the server-side
    // session is revoked by logout. Do not delete local credentials if the
    // control plane cannot confirm the sign-out.
    let _ = client.get("/auth/profile").await?;
    let _ = client.post("/auth/logout", json!({})).await?;
    client.clear_tokens()
}
