use super::*;

pub(super) enum ReadCommand {
    Statistics(Job<StoreStatistics>),
    Search(SearchRequest, Job<SearchResult>),
    GraphPage(GraphPageRequest, Job<GraphPage>),
    EntityLocation(String, Option<String>, Job<Option<EntityLocation>>),
    FileEntities(String, Vec<EntityCategory>, Job<Vec<FileEntity>>),
    Diagnostics(DiagnosticFilter, Job<Vec<DiagnosticRow>>),
    FsmCandidates(Option<String>, Job<Vec<FsmCandidate>>),
    PouDetails(String, Job<PouDetails>),
    EntityOverview(String, Job<EntityOverview>),
    CallsOverview(String, Job<CallsOverview>),
    DashboardHotspots(Job<Vec<DashboardHotspot>>),
    DashboardHealth(Job<DashboardHealth>),
    VariableFlow(String, Job<VariableFlow>),
    FbInstances(String, Job<Vec<FbInstance>>),
    CallChain(String, u64, u64, Job<CallChain>),
    Inheritance(String, InheritanceDirection, u64, Job<Vec<InheritanceRow>>),
    InterfaceImplementers(String, Job<Vec<InterfaceImplementer>>),
    GlobalVariables(Option<String>, u64, Job<LimitedRows<VariableListRow>>),
    ImpactAnalysis(String, u64, Job<ImpactAnalysis>),
    PouMetrics(
        Option<String>,
        Option<String>,
        u64,
        Job<LimitedRows<PouMetricsRow>>,
    ),
    Hotspots(HotspotMetric, u64, Job<Vec<HotspotRow>>),
    DataFlow(String, Job<DataFlow>),
    Clones(u64, CloneScope, Job<Vec<CloneGroup>>),
    HealthReport(i64, Job<HealthReport>),
}

impl ReadCommand {
    pub(super) fn run(self, state: &mut DbState, closing: &CancellationToken) {
        match self {
            Self::Statistics(job) => job.run(state, closing, |state, _| read::statistics(state)),
            Self::Search(request, job) => job.run(state, closing, |state, control| {
                search::search(state, request, control)
            }),
            Self::GraphPage(request, job) => job.run(state, closing, |state, control| {
                catalog::graph_page(state, request, control)
            }),
            Self::EntityLocation(name, category, job) => {
                job.run(state, closing, |state, control| {
                    catalog::entity_location(state, name, category, control)
                })
            }
            Self::FileEntities(path, categories, job) => {
                job.run(state, closing, |state, control| {
                    catalog::file_entities(state, path, categories, control)
                })
            }
            Self::Diagnostics(filter, job) => job.run(state, closing, |state, control| {
                catalog::diagnostics(state, filter, control)
            }),
            Self::FsmCandidates(name, job) => job.run(state, closing, |state, control| {
                catalog::fsm_candidates(state, name, control)
            }),
            Self::PouDetails(name, job) => job.run(state, closing, |state, control| {
                catalog::pou_details(state, name, control)
            }),
            Self::EntityOverview(name, job) => job.run(state, closing, |state, control| {
                projections::entity_overview(state, name, control)
            }),
            Self::CallsOverview(name, job) => job.run(state, closing, |state, control| {
                projections::calls_overview(state, name, control)
            }),
            Self::DashboardHotspots(job) => {
                job.run(state, closing, projections::dashboard_hotspots)
            }
            Self::DashboardHealth(job) => job.run(state, closing, |state, _| {
                projections::dashboard_health(state)
            }),
            Self::VariableFlow(name, job) => job.run(state, closing, |state, control| {
                catalog::variable_flow(state, name, control)
            }),
            Self::FbInstances(name, job) => job.run(state, closing, |state, control| {
                analysis::fb_instances(state, name, control)
            }),
            Self::CallChain(name, max_depth, limit, job) => {
                job.run(state, closing, |state, control| {
                    analysis::call_chain(state, name, max_depth, limit, control)
                })
            }
            Self::Inheritance(id, direction, max_depth, job) => {
                job.run(state, closing, |state, control| {
                    analysis::inheritance(state, id, direction, max_depth, control)
                })
            }
            Self::InterfaceImplementers(name, job) => job.run(state, closing, |state, control| {
                analysis::interface_implementers(state, name, control)
            }),
            Self::GlobalVariables(name, limit, job) => job.run(state, closing, |state, control| {
                analysis::global_variables(state, name, limit, control)
            }),
            Self::ImpactAnalysis(name, limit, job) => job.run(state, closing, |state, control| {
                analysis::impact_analysis(state, name, limit, control)
            }),
            Self::PouMetrics(name, file_path, limit, job) => {
                job.run(state, closing, |state, control| {
                    analysis::pou_metrics(state, name, file_path, limit, control)
                })
            }
            Self::Hotspots(metric, limit, job) => job.run(state, closing, |state, control| {
                analysis::hotspots(state, metric, limit, control)
            }),
            Self::DataFlow(name, job) => job.run(state, closing, |state, control| {
                analysis::data_flow(state, name, control)
            }),
            Self::Clones(min_variables, scope, job) => job.run(state, closing, |state, control| {
                analysis::clones(state, min_variables, scope, control)
            }),
            Self::HealthReport(now_ms, job) => job.run(state, closing, |state, control| {
                analysis::health_report(state, now_ms, control)
            }),
        }
    }

    pub(super) fn reject(self) {
        match self {
            Self::Statistics(job) => job.reject(),
            Self::Search(_, job) => job.reject(),
            Self::GraphPage(_, job) => job.reject(),
            Self::EntityLocation(_, _, job) => job.reject(),
            Self::FileEntities(_, _, job) => job.reject(),
            Self::Diagnostics(_, job) => job.reject(),
            Self::FsmCandidates(_, job) => job.reject(),
            Self::PouDetails(_, job) => job.reject(),
            Self::EntityOverview(_, job) => job.reject(),
            Self::CallsOverview(_, job) => job.reject(),
            Self::DashboardHotspots(job) => job.reject(),
            Self::DashboardHealth(job) => job.reject(),
            Self::VariableFlow(_, job) => job.reject(),
            Self::FbInstances(_, job) => job.reject(),
            Self::CallChain(_, _, _, job) => job.reject(),
            Self::Inheritance(_, _, _, job) => job.reject(),
            Self::InterfaceImplementers(_, job) => job.reject(),
            Self::GlobalVariables(_, _, job) => job.reject(),
            Self::ImpactAnalysis(_, _, job) => job.reject(),
            Self::PouMetrics(_, _, _, job) => job.reject(),
            Self::Hotspots(_, _, job) => job.reject(),
            Self::DataFlow(_, job) => job.reject(),
            Self::Clones(_, _, job) => job.reject(),
            Self::HealthReport(_, job) => job.reject(),
        }
    }
}

impl DbHandle {
    pub async fn statistics(&self, token: CancellationToken) -> StoreResult<StoreStatistics> {
        self.submit(token, |job| Command::Read(ReadCommand::Statistics(job)))
            .await
    }
    pub async fn search(
        &self,
        request: SearchRequest,
        token: CancellationToken,
    ) -> StoreResult<SearchResult> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::Search(request, job))
        })
        .await
    }

    pub async fn graph_page(
        &self,
        request: GraphPageRequest,
        token: CancellationToken,
    ) -> StoreResult<GraphPage> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::GraphPage(request, job))
        })
        .await
    }

    pub async fn entity_location(
        &self,
        name: String,
        category: Option<String>,
        token: CancellationToken,
    ) -> StoreResult<Option<EntityLocation>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::EntityLocation(name, category, job))
        })
        .await
    }

    pub async fn file_entities(
        &self,
        path: String,
        categories: Vec<EntityCategory>,
        token: CancellationToken,
    ) -> StoreResult<Vec<FileEntity>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::FileEntities(path, categories, job))
        })
        .await
    }

    pub async fn diagnostics(
        &self,
        filter: DiagnosticFilter,
        token: CancellationToken,
    ) -> StoreResult<Vec<DiagnosticRow>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::Diagnostics(filter, job))
        })
        .await
    }

    pub async fn fsm_candidates(
        &self,
        name: Option<String>,
        token: CancellationToken,
    ) -> StoreResult<Vec<FsmCandidate>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::FsmCandidates(name, job))
        })
        .await
    }

    pub async fn pou_details(
        &self,
        name: String,
        token: CancellationToken,
    ) -> StoreResult<PouDetails> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::PouDetails(name, job))
        })
        .await
    }

    pub async fn entity_overview(
        &self,
        name: String,
        token: CancellationToken,
    ) -> StoreResult<EntityOverview> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::EntityOverview(name, job))
        })
        .await
    }

    pub async fn calls_overview(
        &self,
        name: String,
        token: CancellationToken,
    ) -> StoreResult<CallsOverview> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::CallsOverview(name, job))
        })
        .await
    }

    pub async fn dashboard_hotspots(
        &self,
        token: CancellationToken,
    ) -> StoreResult<Vec<DashboardHotspot>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::DashboardHotspots(job))
        })
        .await
    }

    pub async fn dashboard_health(&self, token: CancellationToken) -> StoreResult<DashboardHealth> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::DashboardHealth(job))
        })
        .await
    }

    pub async fn variable_flow(
        &self,
        name: String,
        token: CancellationToken,
    ) -> StoreResult<VariableFlow> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::VariableFlow(name, job))
        })
        .await
    }

    pub async fn fb_instances(
        &self,
        name: String,
        token: CancellationToken,
    ) -> StoreResult<Vec<FbInstance>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::FbInstances(name, job))
        })
        .await
    }

    pub async fn call_chain(
        &self,
        name: String,
        max_depth: u64,
        limit: u64,
        token: CancellationToken,
    ) -> StoreResult<CallChain> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::CallChain(name, max_depth, limit, job))
        })
        .await
    }

    pub async fn global_variables(
        &self,
        name: Option<String>,
        limit: u64,
        token: CancellationToken,
    ) -> StoreResult<LimitedRows<VariableListRow>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::GlobalVariables(name, limit, job))
        })
        .await
    }

    pub async fn ancestors(
        &self,
        id: String,
        max_depth: u64,
        token: CancellationToken,
    ) -> StoreResult<Vec<InheritanceRow>> {
        self.inheritance(id, InheritanceDirection::Ancestors, max_depth, token)
            .await
    }

    pub async fn descendants(
        &self,
        id: String,
        max_depth: u64,
        token: CancellationToken,
    ) -> StoreResult<Vec<InheritanceRow>> {
        self.inheritance(id, InheritanceDirection::Descendants, max_depth, token)
            .await
    }

    async fn inheritance(
        &self,
        id: String,
        direction: InheritanceDirection,
        max_depth: u64,
        token: CancellationToken,
    ) -> StoreResult<Vec<InheritanceRow>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::Inheritance(id, direction, max_depth, job))
        })
        .await
    }

    pub async fn interface_implementers(
        &self,
        name: String,
        token: CancellationToken,
    ) -> StoreResult<Vec<InterfaceImplementer>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::InterfaceImplementers(name, job))
        })
        .await
    }

    pub async fn impact_analysis(
        &self,
        name: String,
        limit: u64,
        token: CancellationToken,
    ) -> StoreResult<ImpactAnalysis> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::ImpactAnalysis(name, limit, job))
        })
        .await
    }

    pub async fn pou_metrics(
        &self,
        name: Option<String>,
        file_path: Option<String>,
        limit: u64,
        token: CancellationToken,
    ) -> StoreResult<LimitedRows<PouMetricsRow>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::PouMetrics(name, file_path, limit, job))
        })
        .await
    }

    pub async fn hotspots(
        &self,
        metric: HotspotMetric,
        limit: u64,
        token: CancellationToken,
    ) -> StoreResult<Vec<HotspotRow>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::Hotspots(metric, limit, job))
        })
        .await
    }

    pub async fn data_flow(&self, name: String, token: CancellationToken) -> StoreResult<DataFlow> {
        self.submit(token, |job| Command::Read(ReadCommand::DataFlow(name, job)))
            .await
    }

    pub async fn clones(
        &self,
        min_variables: u64,
        scope: CloneScope,
        token: CancellationToken,
    ) -> StoreResult<Vec<CloneGroup>> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::Clones(min_variables, scope, job))
        })
        .await
    }

    pub async fn health_report(
        &self,
        now_ms: i64,
        token: CancellationToken,
    ) -> StoreResult<HealthReport> {
        self.submit(token, |job| {
            Command::Read(ReadCommand::HealthReport(now_ms, job))
        })
        .await
    }
}
