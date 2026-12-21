use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::{HttpTeamsRead, Recipient, arrival_ms, auth, esc, iso_time, local_day, now_ms, oid_of, realtime, s, token_stale, write_synthetic_outbound};
use crate::domain::{Message, Person, Session};

const URL: &str = "https://substrate.office.com/searchservice/api/v2/query";
const PAGE: usize = 25;
const REFINER: &str = concat!(
    "or(andnot(IsDocument:true,Title:or(OneNote_DeletedPages,OneNote_RecycleBin),SecondaryFileExtension:onetoc2,",
    "FileExtension:vtt,ContentClass:ExternalLink,and(ContentClass:STS_List_DocumentLibrary,SiteTemplateId:21),",
    "FileType:or(aspx,htm,html,mhtml),and(ContentTypeId:0x0101009D1CB255DA76424F860D91F20E6C4118*,PromotedState:2)),",
    "ContentTypeId:or(0x010100F3754F12A9B6490D9622A01FE9D8F012,0x0120D520A808*),SecondaryFileExtension:or(wmv,avi,mpg,asf,mp4,ogg,ogv,webm,mov),",
    "FileType:or(ai,bmp,dib,dst,emb,eps,gif,ico,jpeg,jpg,odg,png,rle,svg,tiff,webp,wmf,wpd))"
);

#[derive(Clone, Default, PartialEq)]
pub enum Dates {
    #[default]
    Any,
    Week,
    LastMonth,
    Custom(String, String),
}

#[derive(Clone, Default)]
pub struct Filters {
    pub from: Option<Person>,
    pub dates: Dates,
    pub attachment: bool,
    pub mentions: bool,
}

#[derive(Clone)]
pub struct Query {
    term: String,
    expression: String,
    conversation: String,
    logical: String,
    session: String,
}

#[derive(Clone)]
pub struct Hit {
    pub chat: String,
    pub id: String,
    pub title: String,
    pub sender: String,
    pub preview: String,
}

#[derive(Clone, Default)]
pub struct PersonCard {
    pub person: Person,
    pub email: String,
    pub job_title: String,
    pub department: String,
    pub company: String,
    pub office: String,
    pub phones: Vec<String>,
}

#[derive(Default)]
pub struct Results {
    pub messages: Vec<Hit>,
    pub people: Vec<Recipient>,
    pub cards: Vec<PersonCard>,
    pub files: Vec<(String, String)>,
    pub next: Option<usize>,
    pub warning: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    All,
    Messages(usize),
    People,
}

fn date_day(date: &str) -> Option<i64> {
    let ms = arrival_ms(&format!("{date}T00:00:00Z"))? as i64;
    (ms > 0 && &iso_time(ms / 1000)[..10] == date).then_some(ms / 86_400_000)
}

fn midnight(day: i64) -> String {
    let mut lo = (day - 1) * 86400;
    let mut hi = (day + 1) * 86400;
    while lo < hi {
        let mid = (lo + hi) / 2;
        if local_day(mid as u64 * 1000) < day { lo = mid + 1 } else { hi = mid }
    }
    iso_time(lo).replace('Z', ".000Z")
}

fn dates(range: &Dates) -> Option<(i64, i64)> {
    let today = local_day(now_ms() as u64);
    match range {
        Dates::Any => None,
        Dates::Week => Some((today - 7, today)),
        Dates::LastMonth => {
            let first = |day| date_day(&format!("{}-01", &iso_time(day * 86400)[..7]));
            let end = first(today)?;
            Some((first(end - 1)?, end))
        }
        Dates::Custom(start, end) => Some((date_day(start)?, date_day(end)? + 1)),
    }
}

fn uuid() -> Result<String, String> {
    realtime::uuid().ok_or_else(|| "Could not start Teams search.".into())
}

impl Query {
    pub fn new(term: &str, filters: &Filters, account: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        if filters.dates != Dates::Any {
            let (a, b) = dates(&filters.dates).filter(|(a,b)| a < b).ok_or("Enter a valid date range (YYYY-MM-DD).")?;
            parts.push(format!("sent >= {} AND sent < {}", midnight(a), midnight(b)));
        }
        if filters.attachment { parts.push("hasattachment:yes".into()); }
        if filters.mentions { parts.push(format!("mentions:{}", account.replace('-', ""))); }
        parts.push("NOT (isClientSoftDeleted:TRUE)".into());
        let text = if let Some(person) = &filters.from {
            let oid = oid_of(&person.id).ok_or("Choose an organization member.")?;
            format!("(Extension_SkypeSpaces_ConversationPost_Extension_FromSkypeInternalId_String:8:orgid:{oid}) AND {term}")
        } else { term.to_owned() };
        Ok(Self {
            term: term.into(), expression: format!("{} {text}", parts.join(" AND ")),
            conversation: uuid()?, logical: uuid()?, session: uuid()?,
        })
    }
}

fn timezone() -> String {
    std::env::var("TZ").ok().filter(|s| !s.is_empty()).or_else(|| {
        let path = std::fs::read_link("/etc/localtime").ok()?;
        Some(path.to_str()?.split_once("zoneinfo/")?.1.to_owned())
    }).unwrap_or_else(|| "UTC".into())
}

fn body(query: &Query, kind: &str, offset: usize) -> Value {
    let mut entity = match kind {
        "Message" => {
            let fields: Vec<_> = ["FromSkypeInternalId_String", "FileData_String", "ThreadType_String", "SkypeGroupId_String",
                "SenderTenantId_String", "ImageSrc_String", "ParentMessageId_String", "ImageSrc_String", "AmsReferences_StringArray"]
                .map(|key| format!("Extension_SkypeSpaces_ConversationPost_Extension_{key}")).into();
            json!({"contentSources":["Teams"],"fields":fields,"propertySet":"Optimized","topResultsCount":8})
        }
        "People" => json!({
            "contentSources":["Exchange"],
            "fields":["DisplayName","EmailAddresses","Department","CompanyName","OfficeLocation","Phones","JobTitle",
                "PeopleType","PeopleSubtype","MRI","UserPrincipalName","HomeTenantName","HomeMRI","MTOLabel"],
            "filter":{"And":[{"Or":[{"Term":{"Flags":"NonHidden"}}]},
                {"Or":[{"Term":{"PeopleType":"Person"}},{"Term":{"PeopleType":"Other"}}]},
                {"Or":[{"Term":{"PeopleSubtype":"OrganizationUser"}},{"Term":{"PeopleSubtype":"Guest"}},
                    {"Term":{"PeopleSubtype":"Room"}},{"Term":{"PeopleSubtype":"PersonalContact"}},{"Term":{"PeopleSubtype":"ImplicitContact"}}]}]}
        }),
        _ => json!({
            "contentSources":["OneDriveBusiness","SharePoint","Exchange"],
            "fields":["DefaultEncodingUrl","FileName","FileType","HitHighlightedSummary","LastModifiedTime","LinkingUrl",
                "ModifiedBy","OriginalPath","Path","Title","ServerRedirectedPreviewUrl","SpWebUrl","ChannelGroupId",
                "FileExtension","VisualizationAccessURL","LastSharedWithMailboxOwnerByDisplayName","LastSharedWithMailboxOwnerDateTime",
                "FileContextType","ClassicAttachmentVisualizationUrl","UniqueId","SiteName","Size","Annotations","ListId","SiteId",
                "WebId","ParentLink","ContentClass"],
            "EnableQueryUnderstanding":false,"EnableSpeller":false,"IdFormat":"EwsId","ParserType":"None","propertySet":"Optimized",
            "HitHighlight":{"HitHighlightedProperties":["HitHighlightedSummary"],"SummaryLength":200},
            "ResultsMerge":{"Type":"Interleaved"},"Sort":[{"Field":"PersonalScore","SortDirection":"Desc"}],
            "extendedQueries":[{"SearchProvider":"SharePoint","Query":{"SourceId":"8413CD39-2156-4E00-B54D-11EFD9ABDB89",
                "EnableQueryRules":false,"TrimDuplicates":false,"BypassResultTypes":true,"ProcessBestBets":false,"ProcessPersonalFavorites":false,
                "EnableInterleaving":false,"EnableMultiGeo":true,"RankingModelId":"ABBAABBA-AAAA-AAAA-CCCC-000000000426","Culture":1033}}],
            "RefiningQueries":[{"RefinerString":REFINER}],"EnableResultAnnotations":true,"AnnotationsCount":1,"MaxOverallAggregationBucketCount":5
        }),
    };
    entity["entityType"] = json!(kind);
    entity["from"] = json!(offset);
    entity["size"] = json!(PAGE);
    let term = if kind == "Message" { &query.expression } else { &query.term };
    entity["query"] = json!({"queryString":term,"displayQueryString":query.term});
    let tab = if kind == "People" { kind.to_string() } else { format!("{kind}s") };
    let mut body = json!({"entityRequests":[entity],"cvid":query.conversation,"logicalId":query.logical,
        "scenario":{"Dimensions":[{"DimensionName":"QueryType","DimensionValue":tab},
            {"DimensionName":"FormFactor","DimensionValue":"general.web.reactSearch"}],"Name":"powerbar"}});
    if kind == "Message" {
        body["timezone"] = json!(timezone());
        body["QueryAlterationOptions"] = json!({"EnableAlteration":true,"EnableSuggestion":true,"SupportedRecourseDisplayTypes":["Suggestion"]});
    } else if kind == "File" {
        body["QueryAlterationOptions"] = json!({"EnableSuggestion":true});
        body["textDecorations"] = json!("Off");
    }
    body
}

fn headers(session: &Session, query: &Query, kind: &str) -> Result<Value, String> {
    let request = uuid()?;
    let anchor = format!("OID:{}@{}", session.account_id, session.tenant_id);
    let extra = if kind == "Message" { "" } else { "EnableFileFiltersViaKQL," };
    let flights = format!("DisableTeamsSharedFilesFilter,QueryMicroservice,KeepAliveEnabledFlight,RequestFileMetaDataExtension,{extra}EnableCAForTeamsFlight,SearchV2Flight,SubstrateSearchFanoutFlight,lutmsearchmsg,TMSParseRefiningQueries");
    let now = now_ms();
    let local_time = iso_time(now / 1000).replace('Z', &format!(".{:03}Z", now % 1000));
    Ok(json!({"Content-Type":"application/json","X-Client-UI-Language":"userLocale","X-Client-Version":"T2.1",
        "X-Client-Flights":flights,"x-anchormailbox":anchor,"X-RoutingParameter-SessionKey":anchor,"X-Client-LocalTime":local_time,
        "clientRequestId":request,"client-request-id":request,"x-ms-request-id":request,"client-session-id":query.session,
        "x-ms-session-id":query.session,"X-CafeLatencyHeaderEnabled":"1"}))
}

fn synthetic(dir: &Path, file: &str, request: Value) -> Result<Value, String> {
    let path = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND").ok_or("Missing outbound log")?;
    write_synthetic_outbound(&path, &request);
    let data = std::fs::read(dir.join(file)).map_err(|_| "Search response missing.")?;
    serde_json::from_slice(&data).map_err(|_| "Invalid search response.".into())
}

fn parse(data: &Value, kind: &str, offset: usize, out: &mut Results) -> Result<(), String> {
    let invalid = "Teams search returned an invalid response.";
    let sets = data["EntitySets"].as_array().ok_or(invalid)?;
    let entity = sets.iter().find(|e| e["EntityType"] == kind || kind == "Message" && e["EntityType"] == "Conversation").ok_or(invalid)?;
    for set in entity["ResultSets"].as_array().ok_or(invalid)? {
        if !set["Error"].is_null() { return Err("Teams search failed. Try again.".into()); }
        let rows = set["Results"].as_array().ok_or(invalid)?;
        if kind == "Message" && !rows.is_empty() && set["MoreResultsAvailable"].as_bool()
            .unwrap_or_else(|| set["Total"].as_u64().unwrap_or_default() > (offset + rows.len()) as u64) {
            out.next = Some(offset + PAGE);
        }
        for row in rows {
            let src = &row["Source"];
            match kind {
                "Message" => {
                    let Some(chat) = s(src, "ClientThreadId").or_else(|| s(src,"ClientConversationId")) else { continue };
                    let Some(id) = s(src, "InternetMessageId").or_else(|| src["InternetMessageId"].as_u64().map(|id| id.to_string())) else { continue };
                    if chat.is_empty() || chat.contains(['/', '\\']) || id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) { continue; }
                    let sender = s(&src["Sender"]["EmailAddress"], "Name").or_else(|| s(&src["From"]["EmailAddress"], "Name")).unwrap_or_default();
                    let title = s(src, "ConversationTopic").filter(|s| !s.is_empty()).unwrap_or_else(|| sender.clone());
                    let preview = crate::html::one_line(&s(src, "Preview").unwrap_or_default());
                    out.messages.push(Hit { chat, id, sender, title, preview });
                }
                "People" => {
                    let (Some(id), Some(name)) = (s(src,"MRI"), s(src,"DisplayName")) else { continue };
                    let email = src["EmailAddresses"][0].as_str().map(str::to_owned).or_else(|| s(src,"UserPrincipalName")).unwrap_or_default();
                    out.cards.push(PersonCard {
                        person: Person { id: id.clone(), name: name.clone() },
                        email: email.clone(),
                        job_title: s(src,"JobTitle").unwrap_or_default(),
                        department: s(src,"Department").unwrap_or_default(),
                        company: s(src,"CompanyName").unwrap_or_default(),
                        office: s(src,"OfficeLocation").unwrap_or_default(),
                        phones: src["Phones"].as_array().map(|items| items.iter().filter_map(|item| s(item,"Number")).collect()).unwrap_or_default(),
                    });
                    out.people.push(Recipient { person: Person { id, name }, email });
                }
                _ => {
                    let Some(name) = s(src,"FileName").or_else(|| s(src,"Filename")).or_else(|| s(src,"Title")) else { continue };
                    let url = ["DefaultEncodingUrl","LinkingUrl","OriginalPath","Path"].iter().filter_map(|k| s(src,k))
                        .find(|url| url.starts_with("https://") && !url.contains(char::is_control)).unwrap_or_default();
                    out.files.push((name, url));
                }
            }
        }
    }
    Ok(())
}

pub fn search(session: &Session, query: &Query, scope: Scope, dir: Option<&Path>) -> Result<Results, String> {
    let offset = match scope { Scope::Messages(n) => n, _ => 0 };
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build());
    let mut token = session.search_token.clone();
    if dir.is_none() && (token.is_empty() || token_stale(&session.search_expiry)) {
        if session.refresh_token.is_empty() { return Err("Sign in again to search Teams.".into()); }
        token = auth::exchange_refresh(&agent, &session.tenant_id, &session.refresh_token, &session.client_id,
            "https://outlook.office.com/search/.default").map_err(|_| "Sign in again to search Teams.")?.0;
    }
    let request = |kind: &str| -> Result<Value, String> {
        let headers = headers(session, query, kind)?;
        let body = body(query, kind, offset);
        if let Some(dir) = dir {
            return synthetic(dir, &format!("search-{kind}-{offset}.json"),
                json!({"type":"server_search","method":"POST","url":URL,"headers":headers,"body":body}));
        }
        let mut post = agent.post(URL).header("Authorization", format!("Bearer {token}"));
        for (key, value) in headers.as_object().unwrap() {
            post = post.header(key.as_str(), value.as_str().unwrap());
        }
        post.send_json(&body).map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("Teams search returned HTTP {code}."),
            _ => "Could not reach Teams search.".into(),
        })?.body_mut().with_config().limit(8_000_000).read_json().map_err(|_| "Could not read search results.".into())
    };
    let mut out = Results::default();
    let kinds: &[&str] = match scope {
        Scope::All => &["Message", "People", "File"],
        Scope::Messages(_) => &["Message"],
        Scope::People => &["People"],
    };
    std::thread::scope(|threads| {
        let request = &request;
        let jobs: Vec<_> = kinds.iter().map(|kind| (kind, threads.spawn(move || request(kind)))).collect();
        for (kind, job) in jobs {
            let response = job.join().map_err(|_| "Search interrupted.")?;
            if let Err(error) = response.and_then(|data| parse(&data, kind, offset, &mut out)) {
                if scope != Scope::All { return Err(error); }
                out.warning = Some(error);
            }
        }
        Ok(out)
    })
}

pub fn load_message(session: &Session, hit: &Hit, dir: Option<&Path>) -> Result<Message, String> {
    if !HttpTeamsRead::validate_csa_base(&session.csa_base) { return Err("Invalid Teams location.".into()); }
    let url = format!("{}/api/v1/chats/{}/messages/{}", session.csa_base.trim_end_matches('/'), esc(&hit.chat), esc(&hit.id));
    let client = HttpTeamsRead::new(session.clone());
    let data = if let Some(dir) = dir {
        synthetic(dir, "search-target.json", json!({"type":"search_target","method":"GET","url":url}))?
    } else {
        client.get_json(&url, &session.csa_token, None).map_err(|_| "Could not load this message.")?
    };
    client.parse_message(&hit.chat, data.get("message").unwrap_or(&data))
        .filter(|m| m.id == hit.id && (!m.html.is_empty() || !m.attachments.is_empty()))
        .ok_or_else(|| "This message is no longer available.".into())
}
