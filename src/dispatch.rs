use crate::{
    api::ApiClient,
    apps, auth,
    cli::{
        AppCommands, AuthCommands, Cli, Commands, ContextCommands, DatabaseCommands,
        DiagnosticsCommands, FileCommands, JobCommands, LogCommands, ServerCommands,
        ServiceCommands, TerminalCommands,
    },
    config, credentials, database_services, diagnostics, files, fleet, jobs, logs, onboarding,
    services, terminal,
};
use anyhow::{bail, Context as _, Result};
use clap::Parser;
use comfy_table::Table;
use config::{Config, ServerContext};
use dialoguer::{Confirm, Input, Select};
use serde_json::{json, Value};
use std::io::IsTerminal;

pub async fn run() -> Result<()> {
    let cli = Cli::parse();
    let json_output = cli.json;
    let context_override = cli.context.clone();
    let server_override = cli.server.clone();
    let assume_yes = cli.yes;
    let watch_output = cli.watch;
    let operation_options = OperationOptions {
        assume_yes,
        json_output,
        watch_output,
    };
    let mut config = config::load()?;

    match cli.command {
        Commands::Init { url, email } => {
            if json_output {
                bail!(
                    "The initialization wizard is interactive. Run serveros init without --json."
                );
            }
            onboarding::run(&mut config, context_override.as_deref(), url, email).await?;
            return Ok(());
        }
        Commands::Context(command) => {
            return handle_context(
                command,
                &mut config,
                context_override.as_deref(),
                json_output,
            );
        }
        Commands::Auth(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            match command {
                AuthCommands::Login { email } => {
                    let user = auth::login(&name, &context, email).await?;
                    if json_output {
                        print_json(
                            &json!({ "authenticated": true, "context": name, "user": user }),
                        );
                    } else {
                        let email = user
                            .get("email")
                            .and_then(Value::as_str)
                            .unwrap_or("account");
                        println!("Signed in to {} as {email}.", context.url);
                    }
                }
                AuthCommands::Status => {
                    let user = auth::status(&name, &context).await?;
                    if json_output {
                        print_json(
                            &json!({ "authenticated": true, "context": name, "user": user }),
                        );
                    } else {
                        println!("Authenticated");
                        print_field("Panel", &context.url);
                        print_field("Email", value_string(&user, "email"));
                        print_field("Name", value_string(&user, "displayName"));
                    }
                }
                AuthCommands::Logout => {
                    auth::logout(&name, &context).await?;
                    if json_output {
                        print_json(&json!({ "authenticated": false, "context": name }));
                    } else {
                        println!("Signed out from {}.", context.url);
                    }
                }
            }
            return Ok(());
        }
        Commands::Servers(command) => {
            let (name, mut context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;

            match command {
                ServerCommands::List => {
                    let (items, _) = list_servers(&mut client).await?;
                    let multi_server = client
                        .license_snapshot()
                        .await
                        .ok()
                        .as_ref()
                        .is_some_and(fleet::supports_multi_server);
                    let items = fleet::visible_servers(items, multi_server);
                    let total = items.len() as u64;
                    if json_output {
                        print_json(&json!({ "items": items, "total": total }));
                    } else {
                        print_server_table(&items);
                    }
                }
                ServerCommands::Show { target } => {
                    let selected =
                        resolve_server(&mut client, &context, target.or(server_override)).await?;
                    let id = required_server_id(&selected)?;
                    let server = client.get(&format!("/servers/{id}")).await?;
                    if json_output {
                        print_json(&server);
                    } else {
                        print_server_details(&server);
                    }
                }
                ServerCommands::Use { target } => {
                    let server = match target.or(server_override) {
                        Some(target) => resolve_server(&mut client, &context, Some(target)).await?,
                        None => choose_default_server(&mut client, &context, json_output).await?,
                    };
                    let id = required_server_id(&server)?;
                    context.default_server_id = Some(id.clone());
                    config.contexts.insert(name.clone(), context);
                    config::save(&config)?;
                    if json_output {
                        print_json(&json!({ "context": name, "serverId": id, "server": server }));
                    } else {
                        println!(
                            "Default VPS set to {} ({id}).",
                            value_string(&server, "name")
                        );
                    }
                }
                ServerCommands::Current => {
                    let server = resolve_server(&mut client, &context, None).await?;
                    let id = required_server_id(&server)?;
                    if context.default_server_id.as_deref() != Some(id.as_str()) {
                        context.default_server_id = Some(id);
                        config.contexts.insert(name.clone(), context.clone());
                        config::save(&config)?;
                    }
                    if json_output {
                        print_json(&server);
                    } else {
                        println!(
                            "{} ({})",
                            value_string(&server, "name"),
                            value_string(&server, "id")
                        );
                    }
                }
                ServerCommands::Status { target } => {
                    let server =
                        resolve_server(&mut client, &context, target.or(server_override)).await?;
                    let metrics = server_metrics(&mut client, &server).await?;
                    if json_output {
                        print_json(&json!({ "server": server, "metrics": metrics }));
                    } else {
                        print_server_status(&server, &metrics);
                    }
                }
                ServerCommands::Metrics { target } => {
                    let server =
                        resolve_server(&mut client, &context, target.or(server_override)).await?;
                    let metrics = server_metrics(&mut client, &server).await?;
                    if json_output {
                        print_json(&metrics);
                    } else {
                        print_metrics(&metrics);
                    }
                }
                ServerCommands::Reboot { target } => {
                    run_server_power_action(
                        &mut client,
                        &context,
                        target.or(server_override),
                        "reboot",
                        assume_yes,
                        json_output,
                    )
                    .await?;
                }
                ServerCommands::Shutdown { target } => {
                    run_server_power_action(
                        &mut client,
                        &context,
                        target.or(server_override),
                        "shutdown",
                        assume_yes,
                        json_output,
                    )
                    .await?;
                }
            }
            return Ok(());
        }
        Commands::Apps(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            let server = resolve_server(&mut client, &context, server_override).await?;
            let server_id = required_server_id(&server)?;
            match command {
                AppCommands::List => {
                    let (items, total) = apps::list(&mut client, &server_id).await?;
                    if json_output {
                        print_json(&json!({ "items": items, "total": total }));
                    } else {
                        apps::print_table(&items, total);
                    }
                }
                AppCommands::Show { target } => {
                    let selected = apps::resolve(&mut client, &server_id, &target).await?;
                    let id = required_application_id(&selected)?;
                    let application = apps::show(&mut client, &id).await?;
                    if json_output {
                        print_json(&application);
                    } else {
                        apps::print_details(&application);
                    }
                }
                AppCommands::Logs { target, lines } => {
                    let selected = apps::resolve(&mut client, &server_id, &target).await?;
                    let id = required_application_id(&selected)?;
                    let result = apps::logs(&mut client, &id, lines).await?;
                    if json_output {
                        print_json(&result);
                    } else {
                        apps::print_logs(&result);
                    }
                }
                AppCommands::Start { target } => {
                    run_application_action(
                        &mut client,
                        &server_id,
                        &server,
                        &target,
                        "start",
                        operation_options,
                    )
                    .await?;
                }
                AppCommands::Stop { target } => {
                    run_application_action(
                        &mut client,
                        &server_id,
                        &server,
                        &target,
                        "stop",
                        operation_options,
                    )
                    .await?;
                }
                AppCommands::Restart { target } => {
                    run_application_action(
                        &mut client,
                        &server_id,
                        &server,
                        &target,
                        "restart",
                        operation_options,
                    )
                    .await?;
                }
                AppCommands::Deploy {
                    target,
                    version,
                    migration_backup_provider,
                    migration_backup_database,
                    migration_backup_id,
                } => {
                    let selected = apps::resolve(&mut client, &server_id, &target).await?;
                    let id = required_application_id(&selected)?;
                    let backup = match (
                        migration_backup_provider.as_deref(),
                        migration_backup_database.as_deref(),
                        migration_backup_id.as_deref()
                    ) {
                        (Some(provider), Some(database), Some(backup_id)) => Some((provider, database, backup_id)),
                        (None, None, None) => None,
                        _ => bail!("Provide all three migration backup options: provider, database and id."),
                    };
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "Deploy version '{version}' to application '{}' on '{}'?",
                            value_string(&selected, "name"),
                            value_string(&server, "name")
                        ),
                    )?;
                    let result = apps::deploy(&mut client, &id, &version, backup).await?;
                    present_operation_result(&mut client, &result, json_output, watch_output, 5)
                        .await?;
                }
            }
            return Ok(());
        }
        Commands::Services(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            let server = resolve_server(&mut client, &context, server_override).await?;
            let server_id = required_server_id(&server)?;
            match command {
                ServiceCommands::List => {
                    let items = services::list(&mut client, &server_id).await?;
                    if json_output {
                        let total = items.len();
                        print_json(&json!({ "items": items, "total": total }));
                    } else {
                        services::print_table(&items);
                    }
                }
                ServiceCommands::Show { unit } => {
                    let items = services::list(&mut client, &server_id).await?;
                    let service = services::find(&items, &unit).with_context(|| {
                        format!("No system service matches '{unit}'. Run serveros services list.")
                    })?;
                    if json_output {
                        print_json(&service);
                    } else {
                        services::print_details(&service);
                    }
                }
                ServiceCommands::Logs { unit } => {
                    let result = services::logs(&mut client, &server_id, &unit).await?;
                    if json_output {
                        print_json(&result);
                    } else {
                        services::print_logs(&result);
                    }
                }
                ServiceCommands::Start { unit } => {
                    run_service_action(
                        &mut client,
                        &server_id,
                        &server,
                        &unit,
                        "start",
                        operation_options,
                    )
                    .await?;
                }
                ServiceCommands::Stop { unit } => {
                    run_service_action(
                        &mut client,
                        &server_id,
                        &server,
                        &unit,
                        "stop",
                        operation_options,
                    )
                    .await?;
                }
                ServiceCommands::Restart { unit } => {
                    run_service_action(
                        &mut client,
                        &server_id,
                        &server,
                        &unit,
                        "restart",
                        operation_options,
                    )
                    .await?;
                }
                ServiceCommands::Reload { unit } => {
                    run_service_action(
                        &mut client,
                        &server_id,
                        &server,
                        &unit,
                        "reload",
                        operation_options,
                    )
                    .await?;
                }
            }
            return Ok(());
        }
        Commands::Jobs(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            match command {
                JobCommands::List { limit } => {
                    let items = jobs::list(&mut client, limit).await?;
                    if json_output {
                        let total = items.len();
                        print_json(&json!({ "items": items, "total": total }));
                    } else {
                        jobs::print_table(&items);
                    }
                }
                JobCommands::Show { id } => {
                    let result = jobs::show(&mut client, &id).await?;
                    if json_output {
                        print_json(&result);
                    } else {
                        jobs::print_job_details(&result);
                    }
                }
                JobCommands::Events { id, after } => {
                    let result = jobs::events(&mut client, &id, after).await?;
                    if json_output {
                        let total = result.len();
                        print_json(&json!({ "events": result, "total": total }));
                    } else {
                        jobs::print_events(&result);
                    }
                }
                JobCommands::Watch {
                    id,
                    interval_seconds,
                    timeout_seconds,
                } => {
                    jobs::watch(
                        &mut client,
                        &id,
                        interval_seconds,
                        timeout_seconds,
                        json_output,
                    )
                    .await?;
                }
                JobCommands::Cancel { id } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!("Request cancellation for operation {id}?"),
                    )?;
                    let result = jobs::cancel(&mut client, &id).await?;
                    present_operation_result(&mut client, &result, json_output, watch_output, 5)
                        .await?;
                }
            }
            return Ok(());
        }
        Commands::Logs(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            match command {
                LogCommands::Sources => {
                    let items = logs::sources(&mut client).await?;
                    if json_output {
                        let total = items.len();
                        print_json(&json!({ "sources": items, "total": total }));
                    } else {
                        logs::print_sources(&items);
                    }
                }
                LogCommands::Query {
                    sources,
                    filter,
                    level,
                    regex,
                    lines,
                    since,
                    until,
                } => {
                    let result = logs::query(
                        &mut client,
                        logs::QueryOptions {
                            requested_sources: &sources,
                            filter: filter.as_deref(),
                            level,
                            regex,
                            line_cap: lines,
                            since: since.as_deref(),
                            until: until.as_deref(),
                        },
                    )
                    .await?;
                    logs::print_result(&result, json_output);
                }
            }
            return Ok(());
        }

        Commands::Files(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            require_pro_runtime(&mut client, "remote file management").await?;
            let server = resolve_server(&mut client, &context, server_override).await?;
            let server_id = required_server_id(&server)?;
            let server_name = value_string(&server, "name");
            match command {
                FileCommands::List { path } => {
                    let result = files::list(&mut client, &server_id, &path).await?;
                    if json_output {
                        print_json(&result);
                    } else {
                        files::print_listing(&result);
                    }
                }
                FileCommands::Upload { local, destination } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "Upload '{}' to '{}' on '{}'?",
                            local.display(),
                            destination,
                            server_name
                        ),
                    )?;
                    let result =
                        files::upload(&mut client, &server_id, &local, &destination).await?;
                    if json_output {
                        print_json(&result);
                    } else {
                        let count = result
                            .get("count")
                            .and_then(Value::as_u64)
                            .or_else(|| {
                                result
                                    .get("uploaded")
                                    .and_then(Value::as_array)
                                    .map(|items| items.len() as u64)
                            })
                            .unwrap_or(1);
                        println!("Uploaded {count} file(s) to {destination} on {server_name}.");
                    }
                }
                FileCommands::Download {
                    remote,
                    local,
                    overwrite,
                } => {
                    if overwrite && local.exists() {
                        confirm_action(
                            assume_yes,
                            json_output,
                            &format!(
                                "Replace local file '{}' with remote file '{}'?",
                                local.display(),
                                remote
                            ),
                        )?;
                    }
                    let bytes =
                        files::download(&mut client, &server_id, &remote, &local, overwrite)
                            .await?;
                    if json_output {
                        print_json(&json!({ "remote": remote, "local": local, "bytes": bytes }));
                    } else {
                        println!(
                            "Downloaded {remote} to {} ({bytes} bytes).",
                            local.display()
                        );
                    }
                }
                FileCommands::CreateFile { directory, name } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!("Create file '{name}' in '{directory}' on '{server_name}'?"),
                    )?;
                    let result =
                        files::create_file(&mut client, &server_id, &directory, &name).await?;
                    print_file_mutation("Created file", &result, json_output);
                }
                FileCommands::CreateFolder { directory, name } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!("Create folder '{name}' in '{directory}' on '{server_name}'?"),
                    )?;
                    let result =
                        files::create_folder(&mut client, &server_id, &directory, &name).await?;
                    print_file_mutation("Created folder", &result, json_output);
                }
                FileCommands::Rename { path, new_name } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!("Rename remote path '{path}' to '{new_name}' on '{server_name}'?"),
                    )?;
                    let result = files::rename(&mut client, &server_id, &path, &new_name).await?;
                    print_file_mutation("Renamed remote item", &result, json_output);
                }
                FileCommands::Move { paths, destination } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "move {} remote item(s) to '{destination}' on '{server_name}'?",
                            paths.len()
                        ),
                    )?;
                    let result =
                        files::transfer(&mut client, &server_id, &paths, &destination, "move")
                            .await?;
                    print_file_mutation("Moved remote items", &result, json_output);
                }
                FileCommands::Copy { paths, destination } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "copy {} remote item(s) to '{destination}' on '{server_name}'?",
                            paths.len()
                        ),
                    )?;
                    let result =
                        files::transfer(&mut client, &server_id, &paths, &destination, "copy")
                            .await?;
                    print_file_mutation("Copied remote items", &result, json_output);
                }
                FileCommands::Duplicate { paths } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "Duplicate {} remote item(s) on '{server_name}'?",
                            paths.len()
                        ),
                    )?;
                    let result = files::duplicate(&mut client, &server_id, &paths).await?;
                    print_file_mutation("Duplicated remote items", &result, json_output);
                }
                FileCommands::Restore { paths } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "Restore {} remote trash item(s) on '{server_name}'?",
                            paths.len()
                        ),
                    )?;
                    let result = files::restore(&mut client, &server_id, &paths).await?;
                    print_file_mutation("Restored remote items", &result, json_output);
                }
                FileCommands::Delete { paths } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "Move {} remote item(s) to trash on '{server_name}'?",
                            paths.len()
                        ),
                    )?;
                    let result = files::delete(&mut client, &server_id, &paths).await?;
                    print_file_mutation("Moved items to trash", &result, json_output);
                }
            }
            return Ok(());
        }
        Commands::Database(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            require_pro_runtime(&mut client, "remote database services").await?;
            let server = resolve_server(&mut client, &context, server_override).await?;
            let server_id = required_server_id(&server)?;
            let server_name = value_string(&server, "name");
            match command {
                DatabaseCommands::Info { engine } => {
                    let result =
                        database_services::read(&mut client, &server_id, engine, "info", &[])
                            .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::Databases { engine } => {
                    let result =
                        database_services::read(&mut client, &server_id, engine, "databases", &[])
                            .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::Backups { engine } => {
                    let action = match engine {
                        database_services::Engine::Mysql => "backups",
                        database_services::Engine::Postgres
                        | database_services::Engine::Mongodb => "backup-list",
                        database_services::Engine::Redis => {
                            bail!("Redis does not expose a fleet backup inventory.")
                        }
                    };
                    let result =
                        database_services::read(&mut client, &server_id, engine, action, &[])
                            .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::Tables { engine, database } => {
                    let result = database_services::read(
                        &mut client,
                        &server_id,
                        engine,
                        "tables",
                        &[("database", database)],
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::Collections { database } => {
                    let result = database_services::read(
                        &mut client,
                        &server_id,
                        database_services::Engine::Mongodb,
                        "collections",
                        &[("database", database)],
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::Keys {
                    pattern,
                    limit,
                    cursor,
                } => {
                    let result = database_services::read(
                        &mut client,
                        &server_id,
                        database_services::Engine::Redis,
                        "keys",
                        &[
                            ("pattern", pattern),
                            ("limit", limit.to_string()),
                            ("cursor", cursor),
                        ],
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::GetKey { key } => {
                    let result = database_services::read(
                        &mut client,
                        &server_id,
                        database_services::Engine::Redis,
                        "get-key",
                        &[("key", key)],
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::CreateDatabase {
                    engine,
                    name: database,
                    owner,
                    charset,
                } => {
                    if !matches!(
                        engine,
                        database_services::Engine::Mysql | database_services::Engine::Postgres
                    ) {
                        bail!("Database creation is supported for MySQL and PostgreSQL only.");
                    }
                    if matches!(engine, database_services::Engine::Mysql) && owner.is_some() {
                        bail!("The --owner option is only valid for PostgreSQL.");
                    }
                    if matches!(engine, database_services::Engine::Postgres) && charset.is_some() {
                        bail!("The --charset option is only valid for MySQL.");
                    }
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                            "Create database '{database}' on {server_name} ({})?",
                            engine.as_str()
                        ),
                    )?;
                    let mut body = json!({ "name": database });
                    match engine {
                        database_services::Engine::Mysql => {
                            body["charset"] = json!(charset.unwrap_or_else(|| "utf8mb4".into()))
                        }
                        database_services::Engine::Postgres => {
                            if let Some(owner) = owner {
                                body["owner"] = json!(owner);
                            }
                        }
                        _ => {}
                    }
                    let result = database_services::mutate(
                        &mut client,
                        &server_id,
                        engine,
                        "create-database",
                        body,
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::DropDatabase {
                    engine,
                    name: database,
                } => {
                    if !matches!(engine, database_services::Engine::Mysql) {
                        bail!("Guarded database deletion is currently supported for MySQL only.");
                    }
                    confirm_exact(
                        assume_yes,
                        json_output,
                        "Type the exact database name to confirm DROP",
                        &database,
                    )?;
                    let result = database_services::mutate(
                        &mut client,
                        &server_id,
                        engine,
                        "drop-database",
                        json!({ "name": database, "confirm": "DROP" }),
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::CreateSchema { database, schema } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!(
                        "Create PostgreSQL schema '{schema}' in '{database}' on '{server_name}'?"
                    ),
                    )?;
                    let result = database_services::mutate(
                        &mut client,
                        &server_id,
                        database_services::Engine::Postgres,
                        "create-schema",
                        json!({ "database": database, "schema": schema }),
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::CreateCollection {
                    database,
                    collection,
                } => {
                    confirm_action(assume_yes, json_output, &format!(
                        "Create MongoDB collection '{collection}' in '{database}' on '{server_name}'?"
                    ))?;
                    let result = database_services::mutate(
                        &mut client,
                        &server_id,
                        database_services::Engine::Mongodb,
                        "create-collection",
                        json!({ "database": database, "collection": collection }),
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::SetKey {
                    key,
                    value,
                    ttl,
                    create_only,
                } => {
                    confirm_action(
                        assume_yes,
                        json_output,
                        &format!("Set Redis key '{key}' on '{server_name}'?"),
                    )?;
                    let mut body = json!({ "key": key, "value": value, "createOnly": create_only });
                    if let Some(ttl) = ttl {
                        body["ttl"] = json!(ttl);
                    }
                    let result = database_services::mutate(
                        &mut client,
                        &server_id,
                        database_services::Engine::Redis,
                        "set-key",
                        body,
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
                DatabaseCommands::DeleteKey { key } => {
                    confirm_exact(
                        assume_yes,
                        json_output,
                        "Type the exact Redis key to confirm DELETE",
                        &key,
                    )?;
                    let result = database_services::mutate(
                        &mut client,
                        &server_id,
                        database_services::Engine::Redis,
                        "delete-key",
                        json!({ "key": key, "confirm": "DELETE" }),
                    )
                    .await?;
                    database_services::print_result(&result, json_output);
                }
            }
            return Ok(());
        }
        Commands::Diagnostics(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            require_pro_runtime(&mut client, "remote host diagnostics").await?;
            let server = resolve_server(&mut client, &context, server_override).await?;
            let server_id = required_server_id(&server)?;
            let result = match command {
                DiagnosticsCommands::Disk { refresh, offset } => {
                    diagnostics::disk(&mut client, &server_id, refresh, offset).await?
                }
                DiagnosticsCommands::Browse {
                    path,
                    refresh,
                    offset,
                } => diagnostics::browse(&mut client, &server_id, &path, refresh, offset).await?,
                DiagnosticsCommands::DiskMetrics => {
                    diagnostics::disk_metrics(&mut client, &server_id).await?
                }
            };
            if json_output {
                print_json(&result);
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&result).unwrap_or_else(|_| "{}".into())
                );
            }
            return Ok(());
        }
        Commands::Terminal(command) => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            match command {
                TerminalCommands::Targets => {
                    require_multi_server_access(&mut client).await?;
                    let items = terminal::targets(&mut client).await?;
                    if json_output {
                        let total = items.len();
                        print_json(&json!({ "items": items, "total": total }));
                    } else {
                        terminal::print_targets(&items);
                    }
                }
                TerminalCommands::Connect { target } => {
                    if json_output {
                        bail!("Interactive terminal sessions cannot be combined with --json.");
                    }
                    if let Some(target) = target.or(server_override) {
                        require_multi_server_access(&mut client).await?;
                        let server = resolve_server(&mut client, &context, Some(target)).await?;
                        let server_id = required_server_id(&server)?;
                        terminal::connect(&mut client, &server_id, &value_string(&server, "name"))
                            .await?;
                    } else {
                        terminal::connect(&mut client, "self", "Local host").await?;
                    }
                }
            }
            return Ok(());
        }
        Commands::Status => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            ensure_authenticated(&client)?;
            let server = resolve_server(&mut client, &context, server_override).await?;
            let metrics = server_metrics(&mut client, &server).await?;
            if json_output {
                print_json(&json!({ "server": server, "metrics": metrics }));
            } else {
                print_server_status(&server, &metrics);
            }
        }
        Commands::Doctor => {
            let (name, context) = resolve_context(&config, context_override.as_deref())?;
            let mut client = ApiClient::new(&name, &context)?;
            run_doctor(&mut client, &context, json_output).await?;
        }
    }

    Ok(())
}

fn handle_context(
    command: ContextCommands,
    config: &mut Config,
    context_override: Option<&str>,
    json_output: bool,
) -> Result<()> {
    match command {
        ContextCommands::Add {
            name,
            url,
            set_default,
        } => {
            config::validate_context_name(&name)?;
            let url = config::normalize_base_url(&url)?;
            let changed_url = config
                .contexts
                .get(&name)
                .is_some_and(|existing| existing.url != url);
            if changed_url {
                credentials::delete(&name, &config.contexts[&name].url)?;
            }

            let context = config
                .contexts
                .entry(name.clone())
                .or_insert_with(|| ServerContext {
                    url: url.clone(),
                    default_server_id: None,
                });
            if context.url != url {
                context.url = url.clone();
                context.default_server_id = None;
            }
            if set_default || config.current_context.is_none() {
                config.current_context = Some(name.clone());
            }
            config::save(config)?;

            if json_output {
                print_json(&json!({
                    "name": name,
                    "url": url,
                    "current": config.current_context.as_deref() == Some(name.as_str())
                }));
            } else {
                println!("Added panel context '{name}' ({url}).");
                if config.current_context.as_deref() == Some(name.as_str()) {
                    println!("It is now the active context.");
                }
            }
        }
        ContextCommands::List => {
            if json_output {
                let contexts: Vec<Value> = config
                    .contexts
                    .iter()
                    .map(|(name, context)| {
                        json!({
                            "name": name,
                            "url": context.url,
                            "current": config.current_context.as_deref() == Some(name.as_str()),
                            "defaultServerId": context.default_server_id
                        })
                    })
                    .collect();
                print_json(&json!({ "contexts": contexts }));
            } else if config.contexts.is_empty() {
                println!(
                    "No panel contexts configured. Add one with serveros context add <name> <url>."
                );
            } else {
                let mut table = Table::new();
                table.set_header(vec!["CONTEXT", "PANEL", "DEFAULT SERVER", "ACTIVE"]);
                for (name, context) in &config.contexts {
                    table.add_row(vec![
                        name.clone(),
                        context.url.clone(),
                        context
                            .default_server_id
                            .clone()
                            .unwrap_or_else(|| "—".into()),
                        if config.current_context.as_deref() == Some(name.as_str()) {
                            "yes"
                        } else {
                            ""
                        }
                        .into(),
                    ]);
                }
                println!("{table}");
            }
        }
        ContextCommands::Use { name } => {
            if !config.contexts.contains_key(&name) {
                bail!("Unknown context '{name}'. Add it with serveros context add.");
            }
            config.current_context = Some(name.clone());
            config::save(config)?;
            if json_output {
                print_json(&json!({ "currentContext": name }));
            } else {
                println!("Active context: {name}");
            }
        }
        ContextCommands::Show => {
            let (name, context) = resolve_context(config, context_override)?;
            if json_output {
                print_json(&json!({
                    "name": name,
                    "url": context.url,
                    "defaultServerId": context.default_server_id
                }));
            } else {
                print_field("Context", name);
                print_field("Panel", context.url);
                print_field(
                    "Default server",
                    context
                        .default_server_id
                        .unwrap_or_else(|| "Not selected".into()),
                );
            }
        }
        ContextCommands::Remove { name } => {
            let context = config
                .contexts
                .remove(&name)
                .with_context(|| format!("Unknown context '{name}'"))?;
            credentials::delete(&name, &context.url)?;
            if config.current_context.as_deref() == Some(name.as_str()) {
                config.current_context = config.contexts.keys().next().cloned();
            }
            config::save(config)?;
            if json_output {
                print_json(&json!({ "removed": name, "currentContext": config.current_context }));
            } else {
                println!("Removed context '{name}' and its saved credentials.");
            }
        }
    }
    Ok(())
}

async fn choose_default_server(
    client: &mut ApiClient,
    context: &ServerContext,
    json_output: bool,
) -> Result<Value> {
    let multi_server = client
        .license_snapshot()
        .await
        .ok()
        .as_ref()
        .is_some_and(fleet::supports_multi_server);
    let (all_items, _) = list_servers(client).await?;
    let items = fleet::visible_servers(all_items, multi_server);
    match items.as_slice() {
        [] => bail!("No VPS is available for this account."),
        [server] => return Ok(server.clone()),
        _ => {}
    }

    if json_output {
        bail!("Interactive VPS selection is unavailable with --json. Pass an explicit target to serveros servers use.");
    }
    if !std::io::stdin().is_terminal() {
        bail!("Several VPS instances are available. Run serveros servers use <id-or-name> from a terminal to select one.");
    }

    let labels = items
        .iter()
        .map(|server| {
            let name = value_string(server, "name");
            let id = value_string(server, "id");
            let address = value_string(server, "ipv4");
            if address == "—" {
                format!("{name} ({id})")
            } else {
                format!("{name} · {address} ({id})")
            }
        })
        .collect::<Vec<_>>();
    let default = context
        .default_server_id
        .as_ref()
        .and_then(|id| {
            items
                .iter()
                .position(|server| value_string(server, "id") == *id)
        })
        .unwrap_or(0);
    let selected = Select::new()
        .with_prompt("Choose the default VPS")
        .items(&labels)
        .default(default)
        .interact()
        .context("Could not read VPS selection")?;
    Ok(items[selected].clone())
}

async fn run_doctor(
    client: &mut ApiClient,
    context: &ServerContext,
    json_output: bool,
) -> Result<()> {
    let mut checks = Vec::new();

    match client.get("/auth/profile").await {
        Ok(profile) => checks.push(json!({
            "check": "Panel authentication",
            "status": "pass",
            "detail": value_string(&profile, "email")
        })),
        Err(error) => {
            checks.push(json!({
                "check": "Panel authentication",
                "status": "fail",
                "detail": format!("{error:#}")
            }));
            print_doctor_report(&checks, json_output);
            bail!("The saved panel session is not valid. Run serveros init to reconnect.");
        }
    }

    match client.license_snapshot().await {
        Ok(license) => {
            let plan = license
                .pointer("/entitlements/plan")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            checks.push(json!({
                "check": "Signed license",
                "status": "pass",
                "detail": plan
            }));
        }
        Err(error) => checks.push(json!({
            "check": "Signed license",
            "status": "warn",
            "detail": format!("Could not verify license details: {error}")
        })),
    }

    let server = match resolve_server(client, context, None).await {
        Ok(server) => {
            checks.push(json!({
                "check": "Default VPS",
                "status": "pass",
                "detail": format!("{} ({})", value_string(&server, "name"), value_string(&server, "id"))
            }));
            Some(server)
        }
        Err(error) => {
            checks.push(json!({
                "check": "Default VPS",
                "status": "fail",
                "detail": format!("{error:#}")
            }));
            None
        }
    };

    if let Some(server) = server {
        match server_metrics(client, &server).await {
            Ok(metrics) => checks.push(json!({
                "check": "Host agent",
                "status": if value_string(&metrics, "status") == "online" { "pass" } else { "warn" },
                "detail": format!("{} · {}", value_string(&metrics, "hostname"), value_string(&metrics, "status"))
            })),
            Err(error) => checks.push(json!({
                "check": "Host agent",
                "status": "fail",
                "detail": format!("{error:#}")
            })),
        }
    }

    let healthy = checks.iter().all(|check| check["status"] == "pass");
    print_doctor_report(&checks, json_output);
    if !healthy {
        bail!("One or more checks need attention. See the doctor report above.");
    }
    Ok(())
}

fn print_doctor_report(checks: &[Value], json_output: bool) {
    let healthy = checks.iter().all(|check| check["status"] == "pass");
    if json_output {
        print_json(&json!({ "healthy": healthy, "checks": checks }));
        return;
    }
    let mut table = Table::new();
    table.set_header(vec!["CHECK", "RESULT", "DETAIL"]);
    for check in checks {
        table.add_row(vec![
            value_string(check, "check"),
            value_string(check, "status").to_uppercase(),
            value_string(check, "detail"),
        ]);
    }
    println!("{table}");
    println!(
        "{}",
        if healthy {
            "All checks passed."
        } else {
            "Some checks need attention."
        }
    );
}

fn resolve_context(
    config: &Config,
    override_name: Option<&str>,
) -> Result<(String, ServerContext)> {
    let name = if let Some(name) = override_name {
        name.to_owned()
    } else if let Some(name) = config.current_context.as_ref() {
        name.clone()
    } else if config.contexts.len() == 1 {
        config.contexts.keys().next().cloned().unwrap_or_default()
    } else {
        bail!("No Server OS panel is configured. Run `serveros init` to connect this CLI.");
    };

    let context = config
        .contexts
        .get(&name)
        .with_context(|| {
            format!("Unknown panel connection '{name}'. Run serveros init to configure it.")
        })?
        .clone();
    Ok((name, context))
}

pub(crate) async fn list_servers(client: &mut ApiClient) -> Result<(Vec<Value>, u64)> {
    let mut all = Vec::new();
    let mut page = 1_u64;

    let (all, total) = loop {
        let response = client
            .get(&format!("/servers?limit=100&page={page}"))
            .await?;
        let items = response
            .get("items")
            .and_then(Value::as_array)
            .context("The Server OS API returned an invalid server inventory")?;
        let count = items.len();
        let page_total = response
            .get("total")
            .and_then(Value::as_u64)
            .unwrap_or(count as u64);
        all.extend(items.iter().cloned());

        if all.len() as u64 >= page_total || count == 0 {
            break (all, page_total);
        }
        page += 1;
        if page > 1_000 {
            bail!("Server inventory exceeded the CLI pagination safety limit.");
        }
    };

    Ok((all, total))
}

fn find_server(items: &[Value], selector: &str) -> Result<Option<Value>> {
    if let Some(server) = items
        .iter()
        .find(|server| value_string(server, "id") == selector)
    {
        return Ok(Some((*server).clone()));
    }
    let matches = items
        .iter()
        .filter(|server| value_string(server, "name").eq_ignore_ascii_case(selector))
        .cloned()
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [] => Ok(None),
        [server] => Ok(Some(server.clone())),
        _ => bail!("More than one VPS is named '{selector}'. Use its server ID with --server to identify it unambiguously."),
    }
}

async fn resolve_server(
    client: &mut ApiClient,
    context: &ServerContext,
    selector: Option<String>,
) -> Result<Value> {
    let multi_server = client
        .license_snapshot()
        .await
        .ok()
        .as_ref()
        .is_some_and(fleet::supports_multi_server);
    let explicit_selector = selector.is_some();
    let requested = selector.or_else(|| context.default_server_id.clone());

    // Initialization stores the selected server ID. Resolve that stable ID
    // directly so ordinary commands do not download the whole fleet inventory.
    if let Some(requested) = requested.as_deref() {
        if is_server_id(requested) {
            if let Ok(server) = client
                .get(&format!("/servers/{}", encode_segment(requested)))
                .await
            {
                if multi_server || fleet::is_local_server(&server) {
                    return Ok(server);
                }
                if explicit_selector {
                    bail!("This Server OS installation is in single-server mode. Selecting remote VPS instances requires a Pro runtime and a signed license with more than one server seat. The local VPS is selected automatically.");
                }
                // Ignore a stale remote default after a downgrade; fall back to local.
            }
        }
    }

    let (all_items, _) = list_servers(client).await?;
    let items = fleet::visible_servers(all_items, multi_server);
    if let Some(requested) = requested {
        if let Some(server) = find_server(&items, &requested)? {
            return Ok(server);
        }
        if explicit_selector && !multi_server {
            bail!("This Server OS installation is in single-server mode. Selecting remote VPS instances requires a Pro runtime and a signed license with more than one server seat. The local VPS is selected automatically.");
        }
        if explicit_selector || multi_server {
            bail!("No accessible VPS matches '{requested}'. Run serveros servers list to inspect available servers.");
        }
    }

    if items.len() == 1 {
        return Ok(items[0].clone());
    }
    if items.is_empty() {
        bail!("No local VPS is available. Check that this Server OS installation is enrolled, then run serveros init again.");
    }
    bail!("Choose a VPS with --server <id-or-name> or set a default using serveros servers use <name>. The local VPS is selected automatically during serveros init.");
}

fn is_server_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn required_server_id(server: &Value) -> Result<String> {
    let id = value_string(server, "id");
    if id == "—" {
        bail!("The selected server has no ID.");
    }
    Ok(id)
}

async fn server_metrics(client: &mut ApiClient, server: &Value) -> Result<Value> {
    let id = required_server_id(server)?;
    client.get(&format!("/servers/{id}/stats")).await
}

fn print_server_table(items: &[Value]) {
    if items.is_empty() {
        println!("No servers found.");
        return;
    }

    let mut table = Table::new();
    table.set_header(vec!["NAME", "ID", "ADDRESS", "STATUS", "PROVIDER"]);
    for server in items {
        let address = {
            let ipv4 = value_string(server, "ipv4");
            let ipv6 = value_string(server, "ipv6");
            if ipv4 != "—" {
                ipv4
            } else {
                ipv6
            }
        };
        table.add_row(vec![
            value_string(server, "name"),
            value_string(server, "id"),
            address,
            value_string(server, "status"),
            value_string(server, "provider_id"),
        ]);
    }
    println!("{table}");
}

fn print_server_details(server: &Value) {
    print_field("Name", value_string(server, "name"));
    print_field("ID", value_string(server, "id"));
    print_field("Status", value_string(server, "status"));
    print_field("Provider", value_string(server, "provider_id"));
    print_field("IPv4", value_string(server, "ipv4"));
    print_field("IPv6", value_string(server, "ipv6"));
    print_field("Last seen", value_string(server, "last_seen_at"));
    if let Some(specs) = server.get("specs") {
        println!("Specs: {specs}");
    }
}

fn print_server_status(server: &Value, metrics: &Value) {
    println!(
        "{} ({})",
        value_string(server, "name"),
        value_string(server, "id")
    );
    print_field("Server status", value_string(server, "status"));
    print_field("Agent status", value_string(metrics, "status"));
    print_metrics(metrics);
}

fn print_metrics(metrics: &Value) {
    println!("Host metrics");
    print_field("Hostname", value_string(metrics, "hostname"));
    print_field("Platform", value_string(metrics, "platform"));
    print_field("CPU", format_percent(metrics, "cpuPercent"));
    print_field("Memory", format_percent(metrics, "ramPercent"));
    print_field("Disk", format_percent(metrics, "diskPercent"));
    print_field(
        "Disk used",
        format!("{} GB", value_string(metrics, "diskUsageGb")),
    );
    print_field(
        "Uptime",
        format_duration(metrics.get("uptimeSeconds").and_then(Value::as_u64)),
    );
    print_field(
        "Containers",
        format!(
            "{} running / {} total",
            value_string(metrics, "runningContainerCount"),
            value_string(metrics, "containerCount")
        ),
    );
    print_field("Collected", value_string(metrics, "collectedAt"));
}

fn format_percent(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_f64)
        .map(|number| format!("{number:.1}%"))
        .unwrap_or_else(|| "—".into())
}

fn format_duration(seconds: Option<u64>) -> String {
    let Some(seconds) = seconds else {
        return "—".into();
    };
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

pub(crate) fn value_string(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(boolean)) => boolean.to_string(),
        Some(Value::Null) | None => "—".into(),
        Some(other) => other.to_string(),
    }
}

pub(crate) fn print_field(label: &str, value: impl AsRef<str>) {
    println!("{label:<18} {}", value.as_ref());
}

pub(crate) fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn print_file_mutation(action: &str, result: &Value, json_output: bool) {
    if json_output {
        print_json(result);
        return;
    }
    println!("{action}.");
    let mut printed = false;
    for (label, key) in [
        ("Name", "name"),
        ("Path", "path"),
        ("Destination", "destination"),
        ("Items", "count"),
    ] {
        let value = value_string(result, key);
        if value != "—" {
            print_field(label, value);
            printed = true;
        }
    }
    if !printed {
        println!(
            "{}",
            serde_json::to_string_pretty(result).unwrap_or_else(|_| "{}".into())
        );
    }
}

async fn run_server_power_action(
    client: &mut ApiClient,
    context: &ServerContext,
    selector: Option<String>,
    action: &str,
    assume_yes: bool,
    json_output: bool,
) -> Result<()> {
    require_pro_runtime(client, "VPS power management").await?;
    let server = resolve_server(client, context, selector).await?;
    let server_name = value_string(&server, "name");
    confirm_power_action(assume_yes, json_output, action, &server_name)?;
    let id = required_server_id(&server)?;
    let result = client
        .post(&format!("/servers/{id}/{action}"), json!({}))
        .await?;
    if json_output {
        print_json(&result);
    } else {
        println!(
            "{} request accepted for {}.",
            action.to_uppercase(),
            server_name
        );
        print_server_details(&result);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct OperationOptions {
    assume_yes: bool,
    json_output: bool,
    watch_output: bool,
}

async fn run_application_action(
    client: &mut ApiClient,
    server_id: &str,
    server: &Value,
    target: &str,
    action: &str,
    options: OperationOptions,
) -> Result<()> {
    let selected = apps::resolve(client, server_id, target).await?;
    let id = required_application_id(&selected)?;
    confirm_action(
        options.assume_yes,
        options.json_output,
        &format!(
            "Are you sure you want to {action} application '{}' on '{}'?",
            value_string(&selected, "name"),
            value_string(server, "name")
        ),
    )?;
    let result = apps::action(client, &id, action).await?;
    present_operation_result(
        client,
        &result,
        options.json_output,
        options.watch_output,
        5,
    )
    .await?;
    Ok(())
}

async fn run_service_action(
    client: &mut ApiClient,
    server_id: &str,
    server: &Value,
    unit: &str,
    action: &str,
    options: OperationOptions,
) -> Result<()> {
    confirm_action(
        options.assume_yes,
        options.json_output,
        &format!(
            "Are you sure you want to {action} system service '{unit}' on '{}'?",
            value_string(server, "name")
        ),
    )?;
    let result = services::action(client, server_id, unit, action).await?;
    present_operation_result(
        client,
        &result,
        options.json_output,
        options.watch_output,
        5,
    )
    .await?;
    Ok(())
}

fn ensure_authenticated(client: &ApiClient) -> Result<()> {
    if !client.is_authenticated() {
        bail!("Not signed in. Run serveros init for first-time setup or serveros auth login to sign in again.");
    }
    Ok(())
}

async fn require_pro_runtime(client: &mut ApiClient, feature: &str) -> Result<()> {
    let snapshot = client
        .license_snapshot()
        .await
        .with_context(|| format!("Could not verify the license required for {feature}"))?;
    if !fleet::pro_runtime_available(&snapshot) {
        bail!("{feature} requires the Server OS Pro runtime and an active Pro or unrestricted license. Standard single-server commands remain available.");
    }
    Ok(())
}

async fn require_multi_server_access(client: &mut ApiClient) -> Result<()> {
    let snapshot = client
        .license_snapshot()
        .await
        .context("Could not verify the license required for remote VPS management")?;
    if !fleet::supports_multi_server(&snapshot) {
        bail!("Remote VPS management requires the Pro runtime and a signed license with more than one server seat. This CLI can still manage the local VPS without fleet setup.");
    }
    Ok(())
}

fn required_application_id(application: &Value) -> Result<String> {
    let id = value_string(application, "id");
    if id == "—" {
        bail!("The selected application has no ID.");
    }
    Ok(id)
}

pub(crate) fn encode_segment(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn confirm_action(yes: bool, json_output: bool, prompt: &str) -> Result<()> {
    if yes {
        return Ok(());
    }
    if json_output {
        bail!("Mutating commands with --json require --yes for non-interactive confirmation.");
    }
    if !Confirm::new()
        .with_prompt(prompt)
        .default(false)
        .interact()?
    {
        bail!("Operation cancelled.");
    }
    Ok(())
}

fn confirm_exact(yes: bool, json_output: bool, prompt: &str, expected: &str) -> Result<()> {
    if yes {
        return Ok(());
    }
    if json_output {
        bail!("Exact-name confirmations with --json require --yes.");
    }
    let typed = Input::<String>::new().with_prompt(prompt).interact_text()?;
    if typed != expected {
        bail!("The entered value did not match. Operation cancelled.");
    }
    Ok(())
}

fn confirm_power_action(
    yes: bool,
    json_output: bool,
    action: &str,
    server_name: &str,
) -> Result<()> {
    if yes {
        return Ok(());
    }
    if json_output {
        bail!("Power commands with --json require --yes.");
    }
    let expected = if server_name == "—" {
        "server"
    } else {
        server_name
    };
    let typed = Input::<String>::new()
        .with_prompt(format!("Type '{expected}' to confirm {action}"))
        .interact_text()?;
    if typed != expected {
        bail!("Server name did not match. {action} cancelled.");
    }
    Ok(())
}

async fn present_operation_result(
    client: &mut ApiClient,
    result: &Value,
    json_output: bool,
    watch_output: bool,
    max_interval_seconds: u8,
) -> Result<()> {
    let job = result.get("job").unwrap_or(result);
    let job_id = job
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| result.get("jobId").and_then(Value::as_str))
        .map(str::to_owned);

    if watch_output {
        if let Some(job_id) = job_id.as_deref() {
            return jobs::watch(client, job_id, max_interval_seconds, 0, json_output).await;
        }
    }

    if json_output {
        print_json(result);
        return Ok(());
    }
    if let Some(job_id) = job_id {
        println!("Operation queued.");
        print_field("Job ID", &job_id);
        print_field("Status", value_string(job, "status"));
        println!("Follow it with: serveros jobs watch {job_id}");
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(result).unwrap_or_else(|_| "{}".into())
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_segments_are_encoded_as_single_url_segments() {
        assert_eq!(encode_segment("nginx.service"), "nginx%2Eservice");
        assert_eq!(encode_segment("app/name"), "app%2Fname");
    }

    #[test]
    fn server_id_detection_accepts_only_uuid_shaped_values() {
        assert!(is_server_id("123e4567-e89b-12d3-a456-426614174000"));
        assert!(!is_server_id("production-web"));
        assert!(!is_server_id("123e4567-e89b-12d3-a456-42661417400z"));
    }

    #[test]
    fn server_lookup_accepts_id_and_case_insensitive_name() {
        let servers = vec![json!({ "id": "server-01", "name": "Production Web" })];
        assert!(find_server(&servers, "server-01").unwrap().is_some());
        assert!(find_server(&servers, "production web").unwrap().is_some());
        assert!(find_server(&servers, "unknown").unwrap().is_none());
    }

    #[test]
    fn duplicate_server_names_require_an_id() {
        let servers = vec![
            json!({ "id": "server-01", "name": "Production" }),
            json!({ "id": "server-02", "name": "Production" }),
        ];
        assert!(find_server(&servers, "Production").is_err());
        assert_eq!(
            find_server(&servers, "server-02").unwrap().unwrap()["id"],
            "server-02"
        );
    }

    #[test]
    fn metrics_formatting_handles_missing_values() {
        assert_eq!(
            format_percent(&json!({ "cpuPercent": 42.26 }), "cpuPercent"),
            "42.3%"
        );
        // Rust's formatter rounds exact halfway values to the nearest even digit.
        assert_eq!(
            format_percent(&json!({ "cpuPercent": 42.25 }), "cpuPercent"),
            "42.2%"
        );
        assert_eq!(format_percent(&json!({}), "cpuPercent"), "—");
        assert_eq!(
            value_string(
                &json!({ "runningContainerCount": 3 }),
                "runningContainerCount"
            ),
            "3"
        );
    }

    #[test]
    fn uptime_formatting_is_compact() {
        assert_eq!(format_duration(Some(90)), "1m");
        assert_eq!(format_duration(Some(3_661)), "1h 1m");
        assert_eq!(format_duration(Some(90_061)), "1d 1h 1m");
        assert_eq!(format_duration(None), "—");
    }
}
