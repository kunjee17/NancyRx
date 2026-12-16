# Nancy 2.x parity baseline

Reference: [`v2.0.0`](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4) (`dbdbe9428caea06c17d34a507c9216fe35abadc4`). Tagged source and tests resolve conflicting or outdated wiki examples. The inventory includes all shipped packages and test projects, including test-only model projects.

Features inherited from 1.x remain in scope when present in 2.x. Removed APIs, including the old Token authentication package, and CLR binary compatibility are excluded. Our Rust builder is `Nancy`; the DSL is an off-by-default `macros` feature. WASM is deferred.

## Contract and test matrix

The machine-readable source is [reference/nancy-v2.json](reference/nancy-v2.json). Every row has an implementing issue, owner, pinned source, acceptance scenarios and executable target. Run `python3 scripts/parity.py --feature ID` to execute a completed contract. Planned or partial features return exit code 2, rather than claiming that their behavior passes. The baseline does not require future features to be implemented to validate the inventory. Each issue updates its row only after its full contract is tested.

| ID | Contract / implementing issue | Reference | Test target |
|---|---|---|---|
| baseline | [#3](https://github.com/kunjee17/NancyRx/issues/3) Specify Nancy 2.x behavior and maintain a feature-to-test parity matrix | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src) | `python3 scripts/parity.py --feature baseline` |
| app | [#4](https://github.com/kunjee17/NancyRx/issues/4) Expose a reusable Tower application service | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/INancyEngine.cs) | `python3 scripts/parity.py --feature app` |
| context | [#5](https://github.com/kunjee17/NancyRx/issues/5) Implement request context and typed parameter access | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/NancyContext.cs) | `python3 scripts/parity.py --feature context` |
| response | [#6](https://github.com/kunjee17/NancyRx/issues/6) Define response conversion and HTTP metadata contracts | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Response.cs) | `python3 scripts/parity.py --feature response` |
| browser | [#7](https://github.com/kunjee17/NancyRx/issues/7) Build an in-memory application testing client | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Testing) | `python3 scripts/parity.py --feature browser` |
| modules | [#8](https://github.com/kunjee17/NancyRx/issues/8) Register modules and reusable extension catalogs | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/INancyModuleCatalog.cs) | `python3 scripts/parity.py --feature modules` |
| routes | [#9](https://github.com/kunjee17/NancyRx/issues/9) Implement module-scoped literal routes and HTTP verbs | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Routing) | `python3 scripts/parity.py --feature routes` |
| captures | [#10](https://github.com/kunjee17/NancyRx/issues/10) Capture route parameters and decode paths safely | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Routing/Trie/Nodes/CaptureNode.cs) | `python3 scripts/parity.py --feature captures` |
| optional | [#11](https://github.com/kunjee17/NancyRx/issues/11) Support optional route captures and default values | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Routing/Trie/Nodes/OptionalCaptureNode.cs) | `python3 scripts/parity.py --feature optional` |
| greedy | [#12](https://github.com/kunjee17/NancyRx/issues/12) Implement greedy route captures | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Routing/Trie/Nodes/GreedyCaptureNode.cs) | `python3 scripts/parity.py --feature greedy` |
| regex | [#13](https://github.com/kunjee17/NancyRx/issues/13) Implement regex and composite route segments | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Routing/Trie/Nodes/RegExNode.cs) | `python3 scripts/parity.py --feature regex` |
| constraints | [#14](https://github.com/kunjee17/NancyRx/issues/14) Implement built-in and custom route constraints | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Routing/Constraints) | `python3 scripts/parity.py --feature constraints` |
| selection | [#15](https://github.com/kunjee17/NancyRx/issues/15) Specify route scoring, predicates and ambiguity handling | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Routing/DefaultRouteResolver.cs) | `python3 scripts/parity.py --feature selection` |
| methods | [#16](https://github.com/kunjee17/NancyRx/issues/16) Implement automatic HEAD, OPTIONS and Allow behavior | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/HeadResponse.cs) | `python3 scripts/parity.py --feature methods` |
| routeconfig | [#17](https://github.com/kunjee17/NancyRx/issues/17) Expose routing configuration and replaceable resolver components | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/RouteConfiguration.cs) | `python3 scripts/parity.py --feature routeconfig` |
| metadata | [#18](https://github.com/kunjee17/NancyRx/issues/18) Implement route descriptions and metadata modules | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Metadata.Modules) | `python3 scripts/parity.py --feature metadata` |
| config | [#19](https://github.com/kunjee17/NancyRx/issues/19) Implement the Nancy 2.x configuration environment | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Configuration) | `python3 scripts/parity.py --feature config` |
| bootstrap | [#20](https://github.com/kunjee17/NancyRx/issues/20) Implement startup hooks and application/request lifetimes | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Bootstrapper) | `python3 scripts/parity.py --feature bootstrap` |
| state | [#21](https://github.com/kunjee17/NancyRx/issues/21) Provide application state, request state and dependency factories | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Bootstrapper) | `python3 scripts/parity.py --feature state` |
| globalhooks | [#22](https://github.com/kunjee17/NancyRx/issues/22) Implement application Before, After and OnError pipelines | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/NamedPipelineBase.cs) | `python3 scripts/parity.py --feature globalhooks` |
| modulehooks | [#23](https://github.com/kunjee17/NancyRx/issues/23) Implement module hooks and Tower layer interoperability | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/NancyModule.cs) | `python3 scripts/parity.py --feature modulehooks` |
| errors | [#24](https://github.com/kunjee17/NancyRx/issues/24) Implement status handlers and safe application error responses | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/IStatusCodeHandler.cs) | `python3 scripts/parity.py --feature errors` |
| async | [#25](https://github.com/kunjee17/NancyRx/issues/25) Implement async hooks, cancellation and readiness propagation | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/AsyncNamedPipelineBase.cs) | `python3 scripts/parity.py --feature async` |
| queryform | [#26](https://github.com/kunjee17/NancyRx/issues/26) Bind route, query and URL-encoded form values to typed models | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ModelBinding) | `python3 scripts/parity.py --feature queryform` |
| jsonbind | [#27](https://github.com/kunjee17/NancyRx/issues/27) Implement JSON body deserialization and limits | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ModelBinding/DefaultBodyDeserializers) | `python3 scripts/parity.py --feature jsonbind` |
| xmlbind | [#28](https://github.com/kunjee17/NancyRx/issues/28) Implement XML body deserialization and limits | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Xml) | `python3 scripts/parity.py --feature xmlbind` |
| multipart | [#29](https://github.com/kunjee17/NancyRx/issues/29) Implement multipart forms and uploaded-file streams | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/HttpFile.cs) | `python3 scripts/parity.py --feature multipart` |
| bindpolicy | [#30](https://github.com/kunjee17/NancyRx/issues/30) Implement BindTo, binding policies and overposting protection | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ModelBinding/BindingConfig.cs) | `python3 scripts/parity.py --feature bindpolicy` |
| custombind | [#31](https://github.com/kunjee17/NancyRx/issues/31) Expose custom binders, field-name converters and deserializers | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ModelBinding) | `python3 scripts/parity.py --feature custombind` |
| validation | [#32](https://github.com/kunjee17/NancyRx/issues/32) Implement validation contracts and bind-and-validate helpers | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Validation) | `python3 scripts/parity.py --feature validation` |
| validationadapters | [#33](https://github.com/kunjee17/NancyRx/issues/33) Provide equivalents of DataAnnotations and FluentValidation integrations | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Validation.DataAnnotations) | `python3 scripts/parity.py --feature validationadapters` |
| formatters | [#34](https://github.com/kunjee17/NancyRx/issues/34) Implement text, HTML, JSON, XML, redirect and attachment formatters | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/FormatterExtensions.cs) | `python3 scripts/parity.py --feature formatters` |
| serializers | [#35](https://github.com/kunjee17/NancyRx/issues/35) Expose serializer factories and custom representation converters | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ISerializerFactory.cs) | `python3 scripts/parity.py --feature serializers` |
| negotiation | [#36](https://github.com/kunjee17/NancyRx/issues/36) Implement Accept negotiation and response processors | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Responses/Negotiation) | `python3 scripts/parity.py --feature negotiation` |
| negotiatebuilder | [#37](https://github.com/kunjee17/NancyRx/issues/37) Add per-route negotiation controls | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/NegotiatorExtensions.cs) | `python3 scripts/parity.py --feature negotiatebuilder` |
| extensionnegotiation | [#38](https://github.com/kunjee17/NancyRx/issues/38) Implement extension mappings and Accept coercion conventions | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Conventions) | `python3 scripts/parity.py --feature extensionnegotiation` |
| streaming | [#39](https://github.com/kunjee17/NancyRx/issues/39) Implement streamed, file and materialized response bodies | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Responses/StreamResponse.cs) | `python3 scripts/parity.py --feature streaming` |
| httphelpers | [#40](https://github.com/kunjee17/NancyRx/issues/40) Implement caching helpers and opt-in JSONP responses | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Helpers/CacheHelpers.cs) | `python3 scripts/parity.py --feature httphelpers` |
| viewcontract | [#41](https://github.com/kunjee17/NancyRx/issues/41) Implement view rendering and engine extension contracts | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ViewEngines) | `python3 scripts/parity.py --feature viewcontract` |
| viewlocations | [#42](https://github.com/kunjee17/NancyRx/issues/42) Implement view discovery, location conventions and caches | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ViewEngines) | `python3 scripts/parity.py --feature viewlocations` |
| ssvebasic | [#43](https://github.com/kunjee17/NancyRx/issues/43) Provide lightweight templates with MiniJinja and document SSVE migration | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ViewEngines/SuperSimpleViewEngine) | `python3 scripts/parity.py --feature ssvebasic` |
| ssvecomposition | [#44](https://github.com/kunjee17/NancyRx/issues/44) Provide view composition and extension hooks through existing template engines | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/ViewEngines/SuperSimpleViewEngine) | `python3 scripts/parity.py --feature ssvecomposition` |
| razor | [#45](https://github.com/kunjee17/NancyRx/issues/45) Provide the Rust equivalent of the Nancy Razor integration | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.ViewEngines.Razor) | `python3 scripts/parity.py --feature razor` |
| markdown | [#46](https://github.com/kunjee17/NancyRx/issues/46) Implement the Markdown view-engine adapter | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.ViewEngines.Markdown) | `python3 scripts/parity.py --feature markdown` |
| liquid | [#47](https://github.com/kunjee17/NancyRx/issues/47) Implement the DotLiquid view-engine adapter | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.ViewEngines.DotLiquid) | `python3 scripts/parity.py --feature liquid` |
| mustache | [#48](https://github.com/kunjee17/NancyRx/issues/48) Implement the Nustache/Mustache view-engine adapter | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.ViewEngines.Nustache) | `python3 scripts/parity.py --feature mustache` |
| spark | [#49](https://github.com/kunjee17/NancyRx/issues/49) Provide the Rust equivalent of the Spark view integration | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.ViewEngines.Spark) | `python3 scripts/parity.py --feature spark` |
| precompiled | [#50](https://github.com/kunjee17/NancyRx/issues/50) Support precompiled templates and embedded view deployment | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.ViewEngines.Razor.BuildProviders) | `python3 scripts/parity.py --feature precompiled` |
| rootpath | [#51](https://github.com/kunjee17/NancyRx/issues/51) Implement root-path providers and safe filesystem resolution | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/IRootPathProvider.cs) | `python3 scripts/parity.py --feature rootpath` |
| static | [#52](https://github.com/kunjee17/NancyRx/issues/52) Implement static-content conventions and secure mappings | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/StaticContent.cs) | `python3 scripts/parity.py --feature static` |
| embedded | [#53](https://github.com/kunjee17/NancyRx/issues/53) Implement embedded resources and configurable favicon behavior | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Embedded) | `python3 scripts/parity.py --feature embedded` |
| culture | [#54](https://github.com/kunjee17/NancyRx/issues/54) Implement culture selection and globalization conventions | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Culture) | `python3 scripts/parity.py --feature culture` |
| localization | [#55](https://github.com/kunjee17/NancyRx/issues/55) Implement localized resources and culture-aware view resolution | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Localization) | `python3 scripts/parity.py --feature localization` |
| identity | [#56](https://github.com/kunjee17/NancyRx/issues/56) Implement claims-based principals and module/route authorization | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Security/ModuleSecurity.cs) | `python3 scripts/parity.py --feature identity` |
| cookies | [#57](https://github.com/kunjee17/NancyRx/issues/57) Implement request cookies and response cookie helpers | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Cookies) | `python3 scripts/parity.py --feature cookies` |
| crypto | [#58](https://github.com/kunjee17/NancyRx/issues/58) Implement cryptography-provider and key-management contracts | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Cryptography) | `python3 scripts/parity.py --feature crypto` |
| sessions | [#59](https://github.com/kunjee17/NancyRx/issues/59) Implement cookie-backed sessions and session providers | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Session) | `python3 scripts/parity.py --feature sessions` |
| csrf | [#60](https://github.com/kunjee17/NancyRx/issues/60) Implement anti-forgery tokens and view integration | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Security/Csrf.cs) | `python3 scripts/parity.py --feature csrf` |
| basic | [#61](https://github.com/kunjee17/NancyRx/issues/61) Implement Basic authentication middleware | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Authentication.Basic) | `python3 scripts/parity.py --feature basic` |
| stateless | [#62](https://github.com/kunjee17/NancyRx/issues/62) Implement stateless request authentication hooks | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Authentication.Stateless) | `python3 scripts/parity.py --feature stateless` |
| forms | [#63](https://github.com/kunjee17/NancyRx/issues/63) Implement Forms authentication and login/logout helpers | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Authentication.Forms) | `python3 scripts/parity.py --feature forms` |
| httpsguard | [#64](https://github.com/kunjee17/NancyRx/issues/64) Implement HTTPS requirements and secure redirect generation | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Security/ModuleSecurity.cs) | `python3 scripts/parity.py --feature httpsguard` |
| server | [#65](https://github.com/kunjee17/NancyRx/issues/65) Implement reusable self-host startup and graceful shutdown | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Hosting.Self) | `python3 scripts/parity.py --feature server` |
| hostcontract | [#66](https://github.com/kunjee17/NancyRx/issues/66) Define host adapters and request/response translation conformance | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Hosting.Aspnet) | `python3 scripts/parity.py --feature hostcontract` |
| owin | [#67](https://github.com/kunjee17/NancyRx/issues/67) Implement middleware environment and conditional pass-through | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Owin) | `python3 scripts/parity.py --feature owin` |
| tls | [#68](https://github.com/kunjee17/NancyRx/issues/68) Implement TLS hosting and client-certificate metadata | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Hosting.Self) | `python3 scripts/parity.py --feature tls` |
| proxy | [#69](https://github.com/kunjee17/NancyRx/issues/69) Implement trusted-proxy scheme, host and client-address handling | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Security/SSLProxy.cs) | `python3 scripts/parity.py --feature proxy` |
| websocket | [#70](https://github.com/kunjee17/NancyRx/issues/70) Expose protocol-upgrade hooks and a WebSocket example | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Owin) | `python3 scripts/parity.py --feature websocket` |
| deployment | [#71](https://github.com/kunjee17/NancyRx/issues/71) Document and smoke-test embedded and reverse-proxy deployment | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Hosting.Aspnet) | `python3 scripts/parity.py --feature deployment` |
| tracing | [#72](https://github.com/kunjee17/NancyRx/issues/72) Implement request tracing and route-based instrumentation | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Diagnostics) | `python3 scripts/parity.py --feature tracing` |
| dashboard | [#73](https://github.com/kunjee17/NancyRx/issues/73) Implement secured diagnostics information and configuration views | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Diagnostics) | `python3 scripts/parity.py --feature dashboard` |
| interactive | [#74](https://github.com/kunjee17/NancyRx/issues/74) Implement extensible interactive diagnostics providers | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/Diagnostics/IDiagnosticsProvider.cs) | `python3 scripts/parity.py --feature interactive` |
| richbrowser | [#75](https://github.com/kunjee17/NancyRx/issues/75) Extend the test client with sessions, redirects, HTML and view assertions | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy.Testing) | `python3 scripts/parity.py --feature richbrowser` |
| robustness | [#76](https://github.com/kunjee17/NancyRx/issues/76) Add conformance, property and fuzz regression suites | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/test/Nancy.Tests) | `python3 scripts/parity.py --feature robustness` |
| examples | [#77](https://github.com/kunjee17/NancyRx/issues/77) Publish tested Nancy 2.x migration examples and extension guides | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src) | `python3 scripts/parity.py --feature examples` |
| release | [#78](https://github.com/kunjee17/NancyRx/issues/78) Audit Nancy 2.x parity and prepare the first complete release | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src) | `python3 scripts/parity.py --feature release` |
| syntax | [#79](https://github.com/kunjee17/NancyRx/issues/79) Nancy builder and optional nancy! DSL prototype | [source](https://github.com/NancyFx/Nancy/tree/dbdbe9428caea06c17d34a507c9216fe35abadc4/src/Nancy/NancyModule.cs) | `python3 scripts/parity.py --feature syntax` |

## Golden scenarios and adaptations

`tests/fixtures/nancy-v2/core.tsv` is exercised by `cargo test --test conformance`. Successful response bodies are exact bytes from an explicitly configured sample route; error cases pin status rather than Nancy's default error-page markup. Cases cover query-independent matching, named captures, Unicode, encoded separators, one-pass decoding, 404, 405 and rejected malformed captures.

The Rust adapter matches the encoded path and decodes captures once. Encoded slashes are capture data. Invalid capture escapes/UTF-8 return 400. This is an intentional host-boundary policy; Nancy's host guidance decodes URLs before engine dispatch. Full Nancy 2.x HEAD/OPTIONS handling, alternate verbs, route scoring and constraints are tracked separately. Current prototype behavior is never evidence that those contracts are complete.

Ownership and type safety use Rust traits, explicit registration and shared ownership rather than dynamic C# properties, assembly scanning or CLR container reflection. Engine adapters and host-managed cryptography preserve roles with documented Rust contracts; they do not promise .NET binary compatibility.

## Inventory checks

Run `python3 scripts/parity.py` and `python3 -m unittest discover -s tests -p test_parity.py`. Validation rejects duplicate rows, unpinned sources, missing issue/test targets, orphaned shipped packages and completed rows whose behavior-test files are absent. CI runs these checks in both feature configurations.

Reference projects:
- `src/Nancy` — package; 0 fixture files.
- `src/Nancy.Authentication.Basic` — package; 0 fixture files.
- `src/Nancy.Authentication.Forms` — package; 0 fixture files.
- `src/Nancy.Authentication.Stateless` — package; 0 fixture files.
- `src/Nancy.Embedded` — package; 0 fixture files.
- `src/Nancy.Encryption.MachineKey` — package; 0 fixture files.
- `src/Nancy.Hosting.Aspnet` — package; 0 fixture files.
- `src/Nancy.Hosting.Self` — package; 0 fixture files.
- `src/Nancy.Metadata.Modules` — package; 0 fixture files.
- `src/Nancy.Owin` — package; 0 fixture files.
- `src/Nancy.Testing` — package; 0 fixture files.
- `src/Nancy.Validation.DataAnnotations` — package; 0 fixture files.
- `src/Nancy.Validation.FluentValidation` — package; 0 fixture files.
- `src/Nancy.ViewEngines.DotLiquid` — package; 0 fixture files.
- `src/Nancy.ViewEngines.Markdown` — package; 0 fixture files.
- `src/Nancy.ViewEngines.Nustache` — package; 0 fixture files.
- `src/Nancy.ViewEngines.Razor` — package; 0 fixture files.
- `src/Nancy.ViewEngines.Razor.BuildProviders` — package; 0 fixture files.
- `src/Nancy.ViewEngines.Spark` — package; 0 fixture files.
- `test/Nancy.Authentication.Basic.Tests` — tests; 2 fixture files.
- `test/Nancy.Authentication.Forms.Tests` — tests; 2 fixture files.
- `test/Nancy.Embedded.Tests` — tests; 1 fixture files.
- `test/Nancy.Encryption.MachineKey.Tests` — tests; 2 fixture files.
- `test/Nancy.Hosting.Aspnet.Tests` — tests; 1 fixture files.
- `test/Nancy.Hosting.Self.Tests` — tests; 3 fixture files.
- `test/Nancy.Metadata.Modules.Tests` — tests; 3 fixture files.
- `test/Nancy.Owin.Tests` — tests; 1 fixture files.
- `test/Nancy.Testing.Tests` — tests; 8 fixture files.
- `test/Nancy.Tests` — tests; 133 fixture files.
- `test/Nancy.Tests.Functional` — tests; 5 fixture files.
- `test/Nancy.Validation.DataAnnotations.Tests` — tests; 4 fixture files.
- `test/Nancy.Validation.FluentValidation.Tests` — tests; 3 fixture files.
- `test/Nancy.ViewEngines.DotLiquid.Tests` — tests; 4 fixture files.
- `test/Nancy.ViewEngines.Markdown.Tests` — tests; 2 fixture files.
- `test/Nancy.ViewEngines.Razor.Tests` — tests; 2 fixture files.
- `test/Nancy.ViewEngines.Razor.Tests.Models` — tests; 0 fixture files.
- `test/Nancy.ViewEngines.Spark.Tests` — tests; 2 fixture files.

## Template migration scope

MiniJinja provides the initial runtime view capabilities with its native syntax;
Askama supplies an application-owned compile-time integration. The original
SSVE grammar is not implemented (#116). Optional engine families #45–49 remain
planned in milestone 11, along with Tera #117. Moving those issues does not
remove them from the Nancy 2.x inventory or count them as complete.

## Identity and security evidence

Milestone 8 preserves the Nancy 2 claims, cookie, session, Basic/Forms/Stateless
and HTTPS roles with explicit Rust configuration. See [security contracts and
adaptations](security.md) for authentication/guard ordering, key lifetimes,
wire-format boundaries, cookie/CSRF defaults, API/UI composition and replay limits.

| Contracts | Executable evidence |
|---|---|
| Claims, authorization, crypto vectors, cookie validation, HTTPS | [security_foundation.rs](../tests/security_foundation.rs) |
| Basic prompts/parsing, async identity resolution, precedence/cancellation/redaction | [security_authentication.rs](../tests/security_authentication.rs) |
| Session persistence/restart, bounds, failure/recovery, independent clients | [security_sessions.rs](../tests/security_sessions.rs) |
| CSRF/view isolation, Forms login/logout/expiry/return targets | [security_csrf_forms.rs](../tests/security_csrf_forms.rs) |
| Provider overrides, subpath/module/route guards, private caches, multipart CSRF | [security_boundaries.rs](../tests/security_boundaries.rs) |
| Runnable bearer/CSRF/view/session composition | [security_example.rs](../tests/security_example.rs) |

AES-GCM tests use the published [GCM test case 14](https://boringssl.googlesource.com/boringssl/+/refs/heads/chromium-2987/crypto/cipher/test/aes_256_gcm_tests.txt)
and HMAC tests use [RFC 4231 test case 1](https://www.rfc-editor.org/rfc/rfc4231#section-4.2).
The native crypto algorithms intentionally differ from Nancy's CBC/HMAC frame;
no .NET wire compatibility is claimed. The MachineKey role is an explicit host
key provider rather than an emulated operating-system service.

## Hosting evidence

Milestone 9 implements #65–71 using native Tower/Hyper hosting, optional Rustls
TLS and Tungstenite WebSockets. [Hosting and deployment](hosting.md) documents
ownership, trust boundaries, adapter translations and runnable recipes.

| Contracts | Executable evidence |
|---|---|
| Startup, limits, host errors, drain/cancel and HTTP version | `tests/hosting.rs` |
| Shared memory/network request-response matrix and disconnect | `tests/host_conformance.rs` |
| Original request/body replay and discarded response | `tests/pass_through.rs` |
| Client chain verification, application policy, timeout/reload | `tests/tls.rs` |
| Trusted chain selection, precedence, malformed/spoofed metadata | `tests/proxy.rs` |
| Real echo, origins, auth, limits, cancellation and discarded upgrades | `tests/websockets.rs` |
| Embedded view/asset, bearer/CSRF/session and deployed echo | `tests/hosted_example.rs` |
| Source-free console startup/shutdown | `just host-smoke` |
| Actual nonroot Docker image behind TLS Nginx, restart/session/upgrade | `just docker-smoke` |

The Docker contract requires Docker Compose and OpenSSL. CI runs it as a separate
job. Rustls and WebSocket adapters are opt-in features; core dispatch has no TLS
or WebSocket dependency. Native Rust processes replace the retained .NET hosts'
roles without claiming IIS, HttpListener, OWIN ABI or certificate-store compatibility.


## Diagnostics, test tooling and supported-core candidate

Milestone 10 maps the Nancy 2.x diagnostic roles to an isolated optional wrapper,
bounded lazy traces and explicitly registered typed commands. Native HTML and
MiniJinja replace the old dashboard frontend; no runtime C# evaluator is shipped.
See [diagnostics](diagnostics.md), [tracing](tracing.md) and [testing](testing.md).

| Contracts | Executable evidence |
|---|---|
| Lazy/redacted/bounded traces, errors, subscriber and stream cancellation | `tests/tracing.rs` |
| Isolated password/CSRF dashboard, sliding/revoked sessions, safe settings, commands | `tests/diagnostics.rs` |
| Cookies, redirects, fixtures, DOM and per-request observations | `tests/browser_flows.rs` |
| Pinned Nancy 2 fixture cases and seeded boundary properties | `tests/parity_corpus.rs`, `tests/properties.rs` |
| Native sanitizer fuzz target and reproducible regression seeds | `just fuzz-smoke` |
| NancyFX-to-Rust guide, API/Forms UI and external public-trait extension | `tests/nancyfx_guide.rs`, `just release-check` |
| Actual archive consumers, metadata, licensing, scope and source freshness | `scripts/check-release.py`, `scripts/release-audit.py` |

The [release scope](release.md) is a supported-core candidate: 72 implemented
contracts and five explicitly deferred optional engine roles, across all 37
reference projects. This does not erase deferred work or claim full Nancy package,
CLR or template-grammar compatibility. The machine-readable release audit rejects
silent gaps and stale artifact evidence. Publishing stays disabled.
