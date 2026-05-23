# SheepDesk — Project Phases & Task List

**Based on:** `docs/user-stories.md`, `docs/project-description.md`, `docs/database-schema.md`  
**Last updated:** 2026-05-23  
**Codebase state:** Fresh Laravel 13 install — no application code, no packages beyond the base scaffold.

> **How to use this document**
> - Each sub-phase (e.g. `Phase 2.3`) is a self-contained unit that can be handed to an AI agent.
> - Tasks marked `[x]` are verified complete in the current codebase.
> - **Acceptance Tests** listed under each sub-phase are the Pest feature tests that must be written and passing before the sub-phase is considered done.
> - Commands use `./vendor/bin/sail` as required by CLAUDE.md.

---

## Phase 1 — Foundation & Infrastructure

### Phase 1.1 — Docker & Environment Setup

**Goal:** Configure a reproducible local environment with PostgreSQL, Redis, and Laravel Sail.

**Tasks:**
- [x] Laravel 13 project initialized
- [x] Pest 4 configured (`tests/Pest.php` exists)
- [x] Default migrations created (users, cache, jobs tables)
- [ ] Install `laravel/sail` and publish Docker configuration
- [ ] Configure `docker-compose.yml` with services: `pgsql` (PostgreSQL 16), `redis`
- [ ] Update `.env` and `.env.example` for PostgreSQL (`DB_CONNECTION=pgsql`)
- [ ] Install pgvector extension in the PostgreSQL Docker image (custom Dockerfile or pgvector image)
- [ ] Verify `./vendor/bin/sail up -d` starts all services cleanly
- [ ] Add `APP_URL`, `FRONTEND_URL` to `.env.example`

**Acceptance Tests:**
- `it('connects to postgresql database')` — asserts `DB::connection()->getPdo()` resolves without error
- `it('connects to redis cache')` — asserts `Cache::store('redis')->put('test', 1, 5)` and `get('test')` returns `1`
- `it('runs default migrations cleanly')` — asserts all tables from `Schema::getAllTables()` match the expected baseline

---

### Phase 1.2 — Package Installation

**Goal:** Install all required backend packages and publish their configurations.

**Tasks:**
- [ ] Install `laravel/sanctum` and publish config + migration
- [ ] Install `laravel/reverb` and publish config
- [ ] Install `laravel/horizon` and publish config + assets
- [ ] Install `spatie/laravel-permission` and publish config + migration (enable teams feature in config)
- [ ] Install `spatie/laravel-activitylog` and publish config + migration
- [ ] Install `spatie/laravel-query-builder`
- [ ] Install `spatie/laravel-data`
- [ ] Install `laravel/ai` (Laravel AI SDK) and publish config
- [ ] Install `smalot/pdfparser`, `phpoffice/phpword`, `league/commonmark`
- [ ] Create `config/ai.php` with model keys from environment variables
- [ ] Add all required env variables to `.env.example`

**`config/ai.php` keys:**
```php
return [
    'models' => [
        'embedding'          => env('AI_EMBEDDING_MODEL', 'text-embedding-3-small'),
        'default_generation' => env('AI_DEFAULT_MODEL', 'gpt-4o-mini'),
        'classification'     => env('AI_CLASSIFICATION_MODEL', 'gpt-4o-mini'),
        'premium'            => env('AI_PREMIUM_MODEL', 'gpt-4o'),
    ],
];
```

**Acceptance Tests:**
- `it('has sanctum config published')` — asserts `config('sanctum.stateful')` is not null
- `it('has horizon config published')` — asserts `config('horizon.environments')` is not null
- `it('has spatie permission teams enabled')` — asserts `config('permission.teams')` is `true`
- `it('has ai config with all model keys')` — asserts `config('ai.models.embedding')` is not null

---

### Phase 1.3 — Lookup Table Migrations & Seeders

**Goal:** Create all categorical reference tables and seed them with their fixed values. These tables replace all enum columns throughout the application.

**Tables to create (each gets its own migration):**
`roles`, `ticket_statuses`, `ticket_priorities`, `ticket_sentiments`, `ticket_sources`, `message_types`, `streaming_statuses`, `ai_modes`, `ai_interaction_types`, `document_statuses`, `article_statuses`, `knowledge_visibilities`, `knowledge_source_types`, `usage_metric_types`

**Tasks:**
- [ ] Create migration for each lookup table (id, name, slug, optional description/timestamps)
- [ ] Create a `LookupTableSeeder` that populates all 14 lookup tables with their defined values
- [ ] Register `LookupTableSeeder` in `DatabaseSeeder`
- [ ] Run migrations and seed: `./vendor/bin/sail artisan migrate --seed`

**Seeded values per table (reference `docs/database-schema.md` Notes):**
- `roles`: owner, admin, supervisor, agent, viewer
- `ticket_statuses`: open, in_progress, waiting_customer, waiting_internal, resolved, closed
- `ticket_priorities`: low, medium, high, critical
- `ticket_sentiments`: positive, neutral, negative, angry, urgent, churn_risk
- `ticket_sources`: widget, manual
- `message_types`: customer, agent, ai, system, internal_note
- `streaming_statuses`: pending, streaming, completed, failed
- `ai_modes`: suggestions_only, auto_reply, hybrid
- `ai_interaction_types`: suggested_reply, auto_reply, ticket_summary, sentiment_analysis, priority_analysis, intent_detection, rag_answer, embedding_generation, document_chunking, similar_ticket_search
- `document_statuses`: pending, processing, processed, processing_failed
- `article_statuses`: draft, published, archived
- `knowledge_visibilities`: public, internal, ai_only, archived
- `knowledge_source_types`: knowledge_article, knowledge_document, resolved_ticket
- `usage_metric_types`: tickets_created, messages_sent, ai_requests, ai_input_tokens, ai_output_tokens, embedding_tokens, auto_replies, suggested_replies, documents_processed, storage_mb_used

**Acceptance Tests:**
- `it('seeds all lookup tables with correct values')` — asserts each lookup table has the expected row count and that `slug` values match the spec
- `it('lookup tables have unique slugs')` — asserts `slug` is unique within each table
- `it('has all required ticket statuses')` — asserts `DB::table('ticket_statuses')->where('slug', 'open')->exists()` (and one assertion per expected value)

---

### Phase 1.4 — Plans Seeder

**Goal:** Seed the four product plans (Free, Starter, Pro, Business) with their limits.

**Tasks:**
- [ ] Create `plans` migration (see `docs/database-schema.md` section 2)
- [ ] Create `PlanSeeder` with the four plans defined in `docs/project-description.md` section 13.1
- [ ] Register `PlanSeeder` in `DatabaseSeeder`

**Plan values:**

| Plan | max_agents | max_tickets | max_ai_actions | max_knowledge_articles | max_doc_storage_mb | allows_auto_replies |
|---|---|---|---|---|---|---|
| free | 2 | 100 | 100 | 10 | null | false |
| starter | 5 | 1000 | 2000 | 100 | 100 | false |
| pro | 20 | 10000 | 20000 | null | 1024 | true |
| business | null | null | null | null | null | true |

**Acceptance Tests:**
- `it('seeds four plans')` — asserts `Plan::count()` equals 4
- `it('free plan has correct limits')` — asserts `Plan::where('slug', 'free')->first()->max_agents` equals 2
- `it('pro plan allows auto replies')` — asserts `Plan::where('slug', 'pro')->first()->allows_auto_replies` is true
- `it('business plan has no ticket limit')` — asserts `Plan::where('slug', 'business')->first()->max_tickets_per_month` is null

---

## Phase 2 — Authentication & Multi-Tenancy

### Phase 2.1 — Authentication API (Login, Logout, Password Reset)

**Goal:** Implement stateless JSON API authentication using Laravel Sanctum.

**Files to create:**
- `app/Http/Controllers/Auth/LoginController.php`
- `app/Http/Controllers/Auth/LogoutController.php`
- `app/Http/Controllers/Auth/ForgotPasswordController.php`
- `app/Http/Controllers/Auth/ResetPasswordController.php`
- `app/Http/Controllers/Auth/MeController.php`
- `app/Http/Requests/Auth/LoginRequest.php`
- `routes/api.php` (bootstrap with auth routes under `/api/auth/`)

**Tasks:**
- [ ] Create `routes/api.php` with API route group prefix `/api`
- [ ] Register `api.php` in `bootstrap/app.php`
- [ ] Create `LoginController` — validates credentials, issues Sanctum token, returns user + token
- [ ] Create `LogoutController` — revokes current token
- [ ] Create `MeController` — returns authenticated user with company context
- [ ] Create `ForgotPasswordController` — sends password reset email
- [ ] Create `ResetPasswordController` — validates token and updates password
- [ ] Add Sanctum's `auth:sanctum` middleware to `bootstrap/app.php`

**Acceptance Tests:**
- `it('allows a user to login with valid credentials')` — POST `/api/auth/login` with correct email/password returns 200 with `token` key
- `it('rejects login with invalid credentials')` — POST `/api/auth/login` with wrong password returns 422
- `it('returns authenticated user on me endpoint')` — GET `/api/auth/me` with valid Bearer token returns 200 with user data
- `it('rejects unauthenticated request to me endpoint')` — GET `/api/auth/me` without token returns 401
- `it('allows a user to logout')` — POST `/api/auth/logout` with valid token returns 200 and subsequent `me` call returns 401
- `it('sends password reset email for valid address')` — POST `/api/auth/forgot-password` with valid email returns 200
- `it('ignores unknown email on forgot password')` — POST `/api/auth/forgot-password` with unknown email returns 200 (no enumeration)

---

### Phase 2.2 — Company Registration

**Goal:** Allow a new Owner to register a company and their account in a single request.

**Files to create:**
- `app/Models/Company.php`
- `app/Models/CompanySetting.php`
- `database/migrations/create_companies_table.php`
- `database/migrations/create_company_settings_table.php`
- `database/migrations/create_company_user_table.php`
- `app/Http/Controllers/Auth/RegisterController.php`
- `app/Http/Requests/Auth/RegisterRequest.php`
- `app/Services/CompanyRegistrationService.php`
- `database/factories/CompanyFactory.php`
- `database/factories/CompanySettingFactory.php`

**Tasks:**
- [ ] Create `companies` migration (see `docs/database-schema.md` section 3)
- [ ] Create `company_settings` migration
- [ ] Create `company_user` pivot migration (with `role_id` FK)
- [ ] Create `Company` and `CompanySetting` Eloquent models with relationships
- [ ] Create `CompanyFactory` and `CompanySettingFactory`
- [ ] Create `CompanyRegistrationService` — wraps DB transaction: create user, create company, create company_settings (defaulting to Hybrid AI mode), assign Owner role via `company_user`
- [ ] Create `RegisterController` — uses the service, returns token on success
- [ ] Add `POST /api/auth/register` route

**Acceptance Tests:**
- `it('registers a company and owner in a single request')` — POST `/api/auth/register` creates a `Company`, `User`, `company_user` row (with owner role), and `CompanySetting`; returns 201 with token
- `it('register generates a unique public_key for the company')` — two registrations produce different `public_key` values
- `it('register defaults company to hybrid ai mode')` — newly created `CompanySetting` has `ai_mode_id` matching the hybrid slug
- `it('register rejects duplicate email')` — second registration attempt with same email returns 422
- `it('register rejects missing required fields')` — missing company_name or email returns 422

---

### Phase 2.3 — Tenant Middleware & Global Scoping

**Goal:** Resolve the active company from the authenticated user's context and enforce tenant isolation on all queries.

**Files to create:**
- `app/Http/Middleware/ResolveTenant.php`
- `app/Services/Tenancy/TenantResolver.php`
- `app/Traits/BelongsToCompany.php` (model trait that adds global scope + helper)

**Tasks:**
- [ ] Create `TenantResolver` service — reads company from authenticated user's `company_user` record, stores in the app container
- [ ] Create `ResolveTenant` middleware — calls `TenantResolver`, binds `current_company` into the service container
- [ ] Create `BelongsToCompany` trait — adds a `GlobalScope` that automatically filters by `company_id`, and a `scopeForCompany()` helper
- [ ] Apply the `BelongsToCompany` trait to all tenant-scoped models (Company, Ticket, Customer, etc.) as they are created
- [ ] Register `ResolveTenant` in the `api` middleware group
- [ ] Create a `TenantAwareTestCase` helper for feature tests that bootstraps a company and authenticates as a user within it

**Acceptance Tests:**
- `it('resolves current company for authenticated user')` — middleware sets the active company correctly from the authenticated user's `company_user` row
- `it('rejects request when user has no company membership')` — request from a user not in any company returns 403
- `it('tenant scope prevents cross-tenant data access')` — a ticket created for Company A is not returned in a query scoped to Company B
- `it('background job receives company id')` — dispatched job has `company_id` in its payload

---

### Phase 2.4 — Role-Based Access Control

**Goal:** Enforce role-based gates on all API endpoints using Spatie Laravel Permission.

**Files to create:**
- `app/Http/Middleware/CheckRole.php`
- `app/Policies/` (one policy per major resource)

**Tasks:**
- [ ] Configure Spatie Permission with teams feature enabled (team = company)
- [ ] Update `User` model to use `HasRoles` trait
- [ ] Create `PermissionSeeder` — defines named permissions (e.g. `manage_users`, `view_reports`, `manage_ai_settings`) and assigns them to roles
- [ ] Create `CheckRole` middleware for route-level role checks
- [ ] Create policies: `TicketPolicy`, `CustomerPolicy`, `KnowledgeArticlePolicy`, `KnowledgeDocumentPolicy`, `CompanyPolicy`
- [ ] Register policies in `AppServiceProvider`

**Acceptance Tests:**
- `it('allows owner to access company settings')` — Owner role can PUT `/api/company/settings`
- `it('prevents agent from accessing company settings')` — Agent role on PUT `/api/company/settings` returns 403
- `it('allows admin to invite users')` — Admin role can POST `/api/users/invite`
- `it('prevents viewer from sending ticket messages')` — Viewer role on POST `/api/tickets/{id}/messages` returns 403
- `it('agent can only access their company tickets')` — Agent cannot read tickets from another company

---

## Phase 3 — Company & User Management

### Phase 3.1 — Company Profile & Settings API

**Goal:** Allow Owners and Admins to read and update company profile and widget settings.

**Files to create:**
- `app/Http/Controllers/CompanyController.php`
- `app/Http/Controllers/CompanySettingController.php`
- `app/Http/Requests/UpdateCompanyRequest.php`
- `app/Http/Requests/UpdateCompanySettingRequest.php`
- `app/Http/Resources/CompanyResource.php`
- `app/Http/Resources/CompanySettingResource.php`

**Tasks:**
- [ ] Create `GET /api/company` and `PUT /api/company` endpoints (owner/admin only)
- [ ] Create `GET /api/company/settings` and `PUT /api/company/settings` endpoints
- [ ] Handle logo file upload on `PUT /api/company` — store in `storage/app/public/logos/`, save path to `logo_path`
- [ ] Handle widget avatar upload on `PUT /api/company/settings` — store path to `widget_avatar_path`
- [ ] Validate `allowed_domains` as an array of valid domain strings
- [ ] Validate `business_hours` JSON structure

**Acceptance Tests:**
- `it('owner can get company profile')` — GET `/api/company` returns company name, slug, logo_path, timezone
- `it('admin can update company name and timezone')` — PUT `/api/company` updates the record and returns updated data
- `it('owner can update widget settings')` — PUT `/api/company/settings` updates welcome message, bot name, and ai_mode_id
- `it('agent cannot update company settings')` — PUT `/api/company/settings` by Agent returns 403
- `it('logo upload stores file and saves path')` — PUT `/api/company` with logo file saves file and `logo_path` is set

---

### Phase 3.2 — User Invitation Flow

**Goal:** Allow Owners and Admins to invite team members via email.

**Files to create:**
- `app/Models/UserInvitation.php`
- `database/migrations/create_user_invitations_table.php`
- `app/Http/Controllers/UserController.php`
- `app/Http/Controllers/InvitationController.php`
- `app/Mail/UserInvitationMail.php`
- `app/Services/UserInvitationService.php`
- `database/factories/UserInvitationFactory.php`

**Tasks:**
- [ ] Create `user_invitations` migration
- [ ] Create `UserInvitation` model + factory
- [ ] Create `UserInvitationService` — generates signed token, sets expiry (+72h), saves invitation, queues `UserInvitationMail`
- [ ] Create `UserInvitationMail` — invitation email with accept link
- [ ] Create `POST /api/users/invite` endpoint (admin/owner only)
- [ ] Create `POST /api/invitations/{token}/accept` public endpoint — validates token not expired, creates user, links to company with role
- [ ] Create `GET /api/users` endpoint — lists company members with role
- [ ] Create `PUT /api/users/{user}` endpoint — update role (admin/owner only)
- [ ] Create `DELETE /api/users/{user}` endpoint — deactivate user (admin/owner only)

**Acceptance Tests:**
- `it('admin can invite a user by email')` — POST `/api/users/invite` creates a `UserInvitation` record and queues the mail
- `it('invited user can accept invitation and gain access')` — POST `/api/invitations/{token}/accept` creates a user, creates `company_user` row with correct role, returns token
- `it('expired invitation token is rejected')` — acceptance attempt with `expires_at` in the past returns 422
- `it('already accepted invitation token is rejected')` — second acceptance attempt on same token returns 422
- `it('owner cannot be removed by admin')` — DELETE `/api/users/{owner}` by Admin returns 403
- `it('listing users only shows members of current company')` — GET `/api/users` does not leak other companies' members

---

### Phase 3.3 — Team Management

**Goal:** Allow Owners and Admins to create teams and assign agents.

**Files to create:**
- `app/Models/Team.php`
- `database/migrations/create_teams_table.php`
- `database/migrations/create_team_user_table.php`
- `app/Http/Controllers/TeamController.php`
- `app/Http/Resources/TeamResource.php`
- `database/factories/TeamFactory.php`
- `database/seeders/DefaultTeamsSeeder.php`

**Tasks:**
- [ ] Create `teams` and `team_user` migrations
- [ ] Create `Team` model with `BelongsToCompany` trait, `belongsToMany` users relationship + factory
- [ ] Create `DefaultTeamsSeeder` — seeds Support, Technical Support, Billing, Sales, Customer Success per company
- [ ] Create CRUD endpoints: `GET /api/teams`, `POST /api/teams`, `PUT /api/teams/{team}`, `DELETE /api/teams/{team}`
- [ ] Create `POST /api/teams/{team}/members` and `DELETE /api/teams/{team}/members/{user}` endpoints

**Acceptance Tests:**
- `it('admin can create a team')` — POST `/api/teams` creates team scoped to current company
- `it('admin can add agent to team')` — POST `/api/teams/{team}/members` creates `team_user` row
- `it('cannot delete team with open tickets')` — DELETE on team with `tickets` returns 422
- `it('team list is scoped to current company')` — teams from another company do not appear in GET `/api/teams`
- `it('default teams are seeded on company creation')` — after `DefaultTeamsSeeder` runs, five expected teams exist

---

## Phase 4 — Customer Management

### Phase 4.1 — Customer CRUD

**Goal:** Auto-create customer records from widget sessions and allow manual management.

**Files to create:**
- `app/Models/Customer.php`
- `database/migrations/create_customers_table.php`
- `app/Http/Controllers/CustomerController.php`
- `app/Http/Resources/CustomerResource.php`
- `app/Services/Customers/CustomerResolverService.php`
- `database/factories/CustomerFactory.php`

**Tasks:**
- [ ] Create `customers` migration
- [ ] Create `Customer` model with `BelongsToCompany` trait + factory
- [ ] Create `CustomerResolverService` — finds existing customer by `(company_id, email)` or `(company_id, external_id)`, creates if not found
- [ ] Create `GET /api/customers`, `GET /api/customers/{customer}` endpoints
- [ ] Create `PUT /api/customers/{customer}` endpoint (update name, email, phone, metadata)

**Acceptance Tests:**
- `it('resolves existing customer by email')` — `CustomerResolverService` returns same customer on duplicate email
- `it('creates new customer when no match found')` — `CustomerResolverService` with unknown email inserts a new record
- `it('customer list is scoped to current company')` — customers from another company don't appear
- `it('agent can view customer profile with ticket history')` — GET `/api/customers/{id}` returns customer with `tickets` count

---

### Phase 4.2 — Customer Notes & Tags

**Goal:** Allow agents to add internal notes and tags to customer records.

**Files to create:**
- `app/Models/CustomerNote.php`
- `app/Models/Tag.php`
- `database/migrations/create_customer_notes_table.php`
- `database/migrations/create_tags_table.php`
- `database/migrations/create_customer_tag_table.php`
- `app/Http/Controllers/CustomerNoteController.php`
- `app/Http/Controllers/CustomerTagController.php`

**Tasks:**
- [ ] Create `customer_notes`, `tags`, and `customer_tag` migrations
- [ ] Create `CustomerNote` and `Tag` models with relationships
- [ ] Create `POST /api/customers/{customer}/notes`, `PUT /api/customers/{customer}/notes/{note}`, `DELETE /api/customers/{customer}/notes/{note}` endpoints
- [ ] Create `POST /api/customers/{customer}/tags` and `DELETE /api/customers/{customer}/tags/{tag}` endpoints
- [ ] Tag creation is on-the-fly (create if not found by slug within company)

**Acceptance Tests:**
- `it('agent can add note to customer')` — POST `/api/customers/{id}/notes` creates a `CustomerNote`
- `it('agent can delete own note')` — DELETE on own note returns 200
- `it('agent cannot delete another agents note')` — DELETE on another agent's note returns 403
- `it('tagging customer creates tag if not exists')` — POST `/api/customers/{id}/tags` with new tag name creates `Tag` and `customer_tag`
- `it('tagging customer with existing tag reuses it')` — same tag name for same company reuses existing `Tag` record

---

## Phase 5 — Ticket Management

### Phase 5.1 — Ticket Migrations & Models

**Goal:** Create all ticket-related tables, models, and factories.

**Files to create:**
- `app/Models/Ticket.php`
- `app/Models/TicketMessage.php`
- `app/Models/TicketSummary.php`
- `database/migrations/create_tickets_table.php`
- `database/migrations/create_ticket_tag_table.php`
- `database/migrations/create_ticket_messages_table.php`
- `database/migrations/create_ticket_summaries_table.php`
- `database/factories/TicketFactory.php`
- `database/factories/TicketMessageFactory.php`

**Tasks:**
- [ ] Create all ticket migrations (see `docs/database-schema.md` section 6)
- [ ] Create `Ticket` model with `BelongsToCompany` trait, all FK relationships, `protocol_number` auto-generation in boot
- [ ] Create `TicketMessage` model with `BelongsToCompany` trait and polymorphic `sender` relationship
- [ ] Create `TicketSummary` model
- [ ] Create `TicketFactory` with meaningful states: `open()`, `closed()`, `withMessages(int $count)`, `withSentiment(string $slug)`
- [ ] Create `TicketMessageFactory` with states: `fromCustomer()`, `fromAgent()`, `fromAi()`, `internal()`

**Acceptance Tests:**
- `it('ticket factory creates valid ticket with required fks')` — `TicketFactory::new()->create()` succeeds without DB errors
- `it('ticket protocol number is unique and auto-generated')` — two tickets from the same company have different protocol numbers
- `it('ticket message polymorphic sender resolves correctly')` — `sender_type = App\\Models\\User` with `sender_id` resolves to a User instance

---

### Phase 5.2 — Ticket CRUD & Inbox API

**Goal:** Full ticket list, creation, and detail endpoints with filtering.

**Files to create:**
- `app/Http/Controllers/TicketController.php`
- `app/Http/Requests/CreateTicketRequest.php`
- `app/Http/Requests/UpdateTicketRequest.php`
- `app/Http/Resources/TicketResource.php`
- `app/Http/Resources/TicketListResource.php`

**Tasks:**
- [ ] Create `GET /api/tickets` with filters via `spatie/laravel-query-builder`: status, priority, sentiment, team_id, assigned_user_id
- [ ] Create `POST /api/tickets` — manual ticket creation by agent
- [ ] Create `GET /api/tickets/{ticket}` — full ticket detail with messages, customer, summary
- [ ] Create `PUT /api/tickets/{ticket}` — update subject, status, priority, team, assigned_user
- [ ] Ensure all ticket queries are scoped by `company_id` via `BelongsToCompany` global scope
- [ ] Add eager loading to avoid N+1 in ticket list (status, priority, sentiment, customer, assignee)

**Acceptance Tests:**
- `it('agent can list tickets scoped to their company')` — GET `/api/tickets` returns only the company's tickets
- `it('ticket list can be filtered by status')` — GET `/api/tickets?filter[status]=open` returns only open tickets
- `it('ticket list can be filtered by priority')` — filter by `critical` returns only critical-priority tickets
- `it('agent can create a manual ticket')` — POST `/api/tickets` creates ticket with source `manual`
- `it('agent can view ticket detail with messages')` — GET `/api/tickets/{id}` returns ticket with messages array
- `it('ticket from another company is not accessible')` — GET `/api/tickets/{foreignId}` returns 404

---

### Phase 5.3 — Ticket Assignment & Status Changes

**Goal:** Allow agents to assign tickets and change their status with proper lifecycle tracking.

**Files to create:**
- `app/Http/Controllers/TicketAssignmentController.php`
- `app/Http/Controllers/TicketStatusController.php`
- `app/Services/Tickets/TicketService.php`

**Tasks:**
- [ ] Create `TicketService` with methods: `assign(Ticket, User|Team)`, `changeStatus(Ticket, TicketStatus)`, `close(Ticket)`, `reopen(Ticket)`
- [ ] `changeStatus` records `first_response_at`, `resolved_at`, `closed_at` on the appropriate transitions
- [ ] `assign` creates a `system` type `TicketMessage` logging the assignment event
- [ ] `changeStatus` creates a `system` type `TicketMessage` logging the status change
- [ ] Create `POST /api/tickets/{ticket}/assign` endpoint
- [ ] Create `POST /api/tickets/{ticket}/close` and `POST /api/tickets/{ticket}/reopen` endpoints
- [ ] Create `PUT /api/tickets/{ticket}` to allow status change inline

**Acceptance Tests:**
- `it('assigns ticket to agent and logs system message')` — POST `/api/tickets/{id}/assign` updates `assigned_user_id` and creates a system message
- `it('closing ticket sets closed_at timestamp')` — POST `/api/tickets/{id}/close` sets `closed_at` and status to `closed`
- `it('reopening ticket clears closed_at and sets status to open')` — POST `/api/tickets/{id}/reopen` resets the closure fields
- `it('changing status to resolved sets resolved_at')` — status change to `resolved` stamps `resolved_at`
- `it('first response is tracked on first agent message')` — `first_response_at` is null until the first agent or AI reply

---

### Phase 5.4 — Ticket Messages & Internal Notes

**Goal:** Allow agents to send replies and internal notes within a ticket.

**Files to create:**
- `app/Http/Controllers/TicketMessageController.php`
- `app/Http/Requests/CreateTicketMessageRequest.php`
- `app/Http/Resources/TicketMessageResource.php`
- `app/Services/Tickets/MessageService.php`

**Tasks:**
- [ ] Create `MessageService` with `sendAgentReply(Ticket, User, string $content)` and `addInternalNote(Ticket, User, string $content)` methods
- [ ] `sendAgentReply` sets `message_type_id` to `agent`, `sender_type = App\Models\User`, updates `tickets.last_message_at`
- [ ] `addInternalNote` sets `message_type_id` to `internal_note`, `is_internal = true`
- [ ] Create `GET /api/tickets/{ticket}/messages` — paginated, hides internal notes from non-agent roles
- [ ] Create `POST /api/tickets/{ticket}/messages` — agent reply
- [ ] Create `POST /api/tickets/{ticket}/internal-notes` — internal note

**Acceptance Tests:**
- `it('agent can send a reply message')` — POST `/api/tickets/{id}/messages` creates a message with type `agent`
- `it('reply updates last_message_at on ticket')` — sending a message updates `tickets.last_message_at`
- `it('agent can add internal note')` — POST `/api/tickets/{id}/internal-notes` creates a message with `is_internal = true`
- `it('internal notes are not returned on customer message list')` — internal notes excluded when fetching without elevated role
- `it('message list is paginated')` — GET `/api/tickets/{id}/messages` includes pagination metadata

---

### Phase 5.5 — Ticket Tags

**Goal:** Allow agents to tag tickets for categorization.

**Files to create:**
- `app/Http/Controllers/TicketTagController.php`

**Tasks:**
- [ ] Create `POST /api/tickets/{ticket}/tags` and `DELETE /api/tickets/{ticket}/tags/{tag}` endpoints
- [ ] Reuse tag creation logic (on-the-fly, scoped by company) from customer tagging

**Acceptance Tests:**
- `it('agent can tag a ticket')` — POST `/api/tickets/{id}/tags` creates `ticket_tag` row
- `it('tagging with existing tag reuses tag record')` — same slug within company returns existing tag
- `it('tag list on ticket includes all attached tags')` — GET `/api/tickets/{id}` includes `tags` array

---

## Phase 6 — Real-Time Support

### Phase 6.1 — Reverb Configuration & Broadcasting Setup

**Goal:** Configure Laravel Reverb as the WebSocket server and set up broadcasting infrastructure.

**Files to create:**
- `app/Events/TicketCreated.php`
- `app/Events/TicketUpdated.php`
- `app/Events/TicketAssigned.php`
- `app/Events/TicketClosed.php`
- `app/Events/MessageCreated.php`
- `routes/channels.php`

**Tasks:**
- [ ] Configure `BROADCAST_CONNECTION=reverb` in `.env`
- [ ] Add `routes/channels.php` with authorization for private channels: `private-company.{companyId}`, `private-ticket.{ticketId}`, `private-agent.{agentId}`
- [ ] Create base event classes implementing `ShouldBroadcast` for: `TicketCreated`, `TicketUpdated`, `TicketAssigned`, `TicketClosed`, `MessageCreated`
- [ ] Each event broadcasts on the correct channel (ticket events → `private-ticket.{ticketId}` AND `private-company.{companyId}`)

**Acceptance Tests:**
- `it('channel auth rejects unauthenticated request')` — POST `/broadcasting/auth` without token returns 403
- `it('channel auth grants access to company member')` — POST `/broadcasting/auth` for `private-company.{id}` by a member of that company returns 200
- `it('channel auth denies access to non-member')` — POST `/broadcasting/auth` for another company's channel returns 403
- `it('TicketCreated event is dispatched when ticket is created')` — `Event::fake()` asserts `TicketCreated` is dispatched with correct ticket payload

---

### Phase 6.2 — Ticket & Message Events

**Goal:** Dispatch real-time events when tickets and messages change.

**Files to create:**
- `app/Events/TicketPriorityChanged.php`
- `app/Events/TicketSentimentChanged.php`
- `app/Events/AiResponseStarted.php`
- `app/Events/AiResponseChunkReceived.php`
- `app/Events/AiResponseCompleted.php`
- `app/Events/AiResponseFailed.php`

**Tasks:**
- [ ] Dispatch `TicketCreated` from `TicketService::create()`
- [ ] Dispatch `MessageCreated` from `MessageService::sendAgentReply()` and `MessageService::addInternalNote()`
- [ ] Dispatch `TicketAssigned` from `TicketService::assign()`
- [ ] Dispatch `TicketClosed` from `TicketService::close()`
- [ ] Dispatch `TicketPriorityChanged` and `TicketSentimentChanged` when those fields change
- [ ] Create `AiResponse*` events for streaming state tracking

**Acceptance Tests:**
- `it('dispatches MessageCreated when agent replies')` — `Event::fake()` asserts `MessageCreated` fires after POST `/api/tickets/{id}/messages`
- `it('dispatches TicketAssigned when ticket is assigned')` — `Event::fake()` asserts `TicketAssigned` fires after POST `/api/tickets/{id}/assign`
- `it('dispatches TicketPriorityChanged when priority changes')` — `Event::fake()` asserts event fires with old and new priority

---

### Phase 6.3 — Typing Indicators

**Goal:** Allow customers and agents to signal when they are typing.

**Files to create:**
- `app/Events/AgentTyping.php`
- `app/Events/CustomerTyping.php`
- `app/Http/Controllers/TypingController.php`

**Tasks:**
- [ ] Create `POST /api/tickets/{ticket}/typing` endpoint — broadcasts `AgentTyping` event (no persistence)
- [ ] Create corresponding widget endpoint (see Phase 7) that broadcasts `CustomerTyping`
- [ ] Both events broadcast only, no DB writes

**Acceptance Tests:**
- `it('agent typing endpoint broadcasts AgentTyping event')` — `Event::fake()` asserts `AgentTyping` is dispatched on POST
- `it('typing endpoint returns 204')` — no body, just status
- `it('unauthorized user cannot trigger typing event')` — unauthenticated POST returns 401

---

## Phase 7 — Public Widget

### Phase 7.1 — Widget Authentication & Domain Validation

**Goal:** Establish a secure, stateless session for widget users using the company's public key.

**Files to create:**
- `app/Http/Middleware/ValidateWidgetRequest.php`
- `app/Services/Widget/WidgetAuthService.php`
- `app/Http/Controllers/Widget/WidgetConfigController.php`
- `routes/widget.php`

**Tasks:**
- [ ] Create `routes/widget.php` under prefix `/api/widget/` with no auth middleware (public)
- [ ] Create `ValidateWidgetRequest` middleware — reads `X-Company-Key` header, resolves company, validates `Origin` header against `allowed_domains`, stores company in app container
- [ ] Create `WidgetAuthService` — resolves company by public key, validates domain
- [ ] Create `GET /api/widget/config/{publicKey}` — returns widget configuration (bot name, colors, welcome message, ai_enabled) without exposing internal settings
- [ ] Add `ValidateWidgetRequest` to widget routes

**Acceptance Tests:**
- `it('widget config is returned for valid public key')` — GET `/api/widget/config/{key}` returns bot_name, primary_color, welcome_message
- `it('widget request is rejected for invalid public key')` — unknown key returns 404
- `it('widget request is rejected for disallowed domain')` — Origin header not in allowed_domains returns 403
- `it('widget config does not expose internal settings')` — response does not include `min_rag_similarity_threshold` or AI mode details

---

### Phase 7.2 — Widget Conversation API

**Goal:** Allow customers to start conversations and send messages through the widget.

**Files to create:**
- `app/Http/Controllers/Widget/ConversationController.php`
- `app/Http/Controllers/Widget/ConversationMessageController.php`
- `app/Http/Requests/Widget/StartConversationRequest.php`
- `app/Services/Widget/ConversationService.php`

**Tasks:**
- [ ] Create `POST /api/widget/conversations` — uses `CustomerResolverService` to find/create customer, creates ticket, generates a signed conversation token (Sanctum or JWT), returns token
- [ ] Create `GET /api/widget/conversations/{conversation}` — returns conversation details
- [ ] Create `GET /api/widget/conversations/{conversation}/messages` — paginated message list (excludes internal notes)
- [ ] Create `POST /api/widget/conversations/{conversation}/messages` — customer sends a message, creates `TicketMessage` with type `customer`, dispatches `MessageCreated` event
- [ ] `ConversationService::handleCustomerMessage()` checks AI mode and conditionally dispatches `GenerateAutoReplyJob` (see Phase 8)
- [ ] Widget conversation endpoints are authenticated via the conversation token (not Sanctum session cookie)

**Acceptance Tests:**
- `it('customer can start a new conversation and receive a token')` — POST `/api/widget/conversations` creates customer + ticket, returns conversation token
- `it('starting conversation with existing email reuses customer record')` — two widget sessions with same email map to same customer
- `it('customer can send a message')` — POST `/api/widget/conversations/{id}/messages` creates a `TicketMessage` with type `customer`
- `it('customer message updates ticket last_message_at')` — `tickets.last_message_at` is updated after message
- `it('message list excludes internal notes')` — GET messages endpoint does not return `is_internal = true` messages
- `it('human handoff flag is set when requested')` — POST with `request_human: true` sets `tickets.human_handoff_requested = true`

---

### Phase 7.3 — Widget Real-Time Channel

**Goal:** Authorize the public widget channel so customers receive messages live.

**Tasks:**
- [ ] Add `public-widget.{conversationId}` channel to `routes/channels.php` — authorize using conversation token
- [ ] Dispatch `MessageCreated` on the widget channel when an agent or AI replies to a widget ticket
- [ ] Dispatch `CustomerTyping` on the widget channel when customer typing endpoint is hit

**Acceptance Tests:**
- `it('widget channel auth succeeds with valid conversation token')` — POST `/broadcasting/auth` for `public-widget.{id}` with valid token returns 200
- `it('agent reply is broadcast on widget channel')` — `Event::fake()` asserts `MessageCreated` fires on `public-widget.{conversationId}` channel after agent reply

---

## Phase 8 — AI Features (Laravel AI SDK)

> All AI agents live in `app/Ai/Agents/`. Services in `app/Services/` orchestrate them. The Laravel AI SDK (`laravel/ai`) is the only LLM integration layer — no custom wrappers around it.

### Phase 8.1 — AI Interaction Logging & Usage Foundation

**Goal:** Create the infrastructure to log every AI call and increment usage records.

**Files to create:**
- `app/Models/AiInteraction.php`
- `database/migrations/create_ai_interactions_table.php`
- `app/Services/AI/AiUsageLogger.php`
- `app/Jobs/UpdateCompanyUsageJob.php`
- `database/factories/AiInteractionFactory.php`

**Tasks:**
- [ ] Create `ai_interactions` migration
- [ ] Create `AiInteraction` model + factory
- [ ] Create `AiUsageLogger` service — called after every AI agent response; creates `AiInteraction` row, dispatches `UpdateCompanyUsageJob`
- [ ] Create `UpdateCompanyUsageJob` — increments `usage_records` for `ai_requests`, `ai_input_tokens`, `ai_output_tokens`
- [ ] `usage_records` upsert: insert row if not exists for (company_id, metric_type, period), otherwise increment quantity

**Acceptance Tests:**
- `it('logs ai interaction after agent call')` — after calling AI agent, `AiInteraction` row is created with correct company_id, type, model, token counts
- `it('usage records are incremented for ai requests')` — after AI interaction, `usage_records` quantity for `ai_requests` increases by 1
- `it('usage records are scoped to current billing period')` — records for different months are separate rows

---

### Phase 8.2 — Sentiment Analysis Agent

**Goal:** Classify the customer's sentiment from ticket messages using the Laravel AI SDK.

**Files to create:**
- `app/Ai/Agents/SentimentAnalysisAgent.php`
- `app/Jobs/AnalyzeTicketSentimentJob.php`
- `app/Http/Controllers/AI/TicketSentimentController.php`

**Tasks:**
- [ ] Create `SentimentAnalysisAgent` — implements `Agent` and `HasStructuredOutput`, SYSTEM_PROMPT defines the classification task; schema returns `sentiment` (enum string), `score` (float), `confidence` (float), `reason` (string)
- [ ] Use model from `config('ai.models.classification')`
- [ ] Create `AnalyzeTicketSentimentJob` — receives ticket, calls agent with recent messages, updates `tickets.ticket_sentiment_id`, `sentiment_score`, `sentiment_confidence`, `sentiment_reason`, dispatches `TicketSentimentChanged` event, logs with `AiUsageLogger`
- [ ] Create `POST /api/tickets/{ticket}/ai/analyze-sentiment` endpoint (admin/supervisor/agent)
- [ ] Auto-dispatch `AnalyzeTicketSentimentJob` on new customer message in `MessageService`

**Acceptance Tests:**
- `it('sentiment analysis agent returns structured output')` — with a mocked LLM response, agent returns array with sentiment, score, confidence, reason keys
- `it('job updates ticket sentiment fields')` — after `AnalyzeTicketSentimentJob::dispatch($ticket)`, ticket has non-null `ticket_sentiment_id`
- `it('sentiment analysis is logged as ai interaction')` — after job runs, `ai_interactions` has a row with type `sentiment_analysis`
- `it('agent can trigger sentiment analysis via api')` — POST `/api/tickets/{id}/ai/analyze-sentiment` returns updated sentiment data

---

### Phase 8.3 — Priority Scoring Service

**Goal:** Compute ticket priority from deterministic rules + AI classification.

**Files to create:**
- `app/Services/Tickets/PriorityScoringService.php`
- `app/Ai/Agents/PriorityClassificationAgent.php`
- `app/Jobs/AnalyzeTicketPriorityJob.php`
- `app/Http/Controllers/AI/TicketPriorityController.php`

**Tasks:**
- [ ] Create `PriorityScoringService` — applies deterministic scoring rules (see `docs/project-description.md` section 12.5); returns an integer score and a reasons array
- [ ] Score → priority mapping: 0–30 = low, 31–60 = medium, 61–85 = high, 86–100 = critical
- [ ] Create `PriorityClassificationAgent` for the AI portion (structured output: `score_modifier` int, `reasoning` string)
- [ ] Create `AnalyzeTicketPriorityJob` — runs `PriorityScoringService`, adds AI modifier, updates `tickets.ticket_priority_id`, `priority_score`, `priority_reason`, dispatches `TicketPriorityChanged`, logs interaction
- [ ] Create `POST /api/tickets/{ticket}/ai/analyze-priority` endpoint

**Scoring rules implemented in `PriorityScoringService`:**

| Signal | Method | Points |
|---|---|---|
| sentiment = negative | Check `ticket_sentiment_id` | +20 |
| sentiment = angry | Check `ticket_sentiment_id` | +30 |
| sentiment = churn_risk | Check `ticket_sentiment_id` | +35 |
| keywords: cancel, cancellation | Scan last message content | +35 |
| no response > 24h | Check `last_message_at` | +25 |
| sentiment = urgent | Check `ticket_sentiment_id` | +30 |
| keyword: outage | Scan last message | +25 |
| keyword: billing, invoice | Scan last message | +10 |

**Acceptance Tests:**
- `it('scores angry ticket as high priority')` — ticket with angry sentiment scores ≥ 61
- `it('scores neutral new ticket as medium priority')` — ticket with no signals scores in 31–60 range
- `it('churn risk plus cancellation keyword scores critical')` — ticket with both signals scores ≥ 86
- `it('priority scoring is logged as ai interaction')` — `ai_interactions` has a row with type `priority_analysis`
- `it('agent can trigger priority analysis via api')` — POST `/api/tickets/{id}/ai/analyze-priority` returns score and reasons

---

### Phase 8.4 — Suggested Reply Agent

**Goal:** Generate AI-suggested reply drafts for agents to review and accept/edit/discard.

**Files to create:**
- `app/Ai/Agents/SuggestedReplyAgent.php`
- `app/Jobs/GenerateSuggestedReplyJob.php`
- `app/Http/Controllers/AI/SuggestedReplyController.php`

**Tasks:**
- [ ] Create `SuggestedReplyAgent` — system prompt instructs the agent to write a professional support reply using provided ticket context + RAG chunks; returns plain text string
- [ ] Create `POST /api/tickets/{ticket}/ai/suggest-reply` endpoint — checks usage limits, calls agent (synchronously for low latency), returns draft reply, logs interaction with `suggested_reply` type
- [ ] Record suggestion outcome in `ai_interactions.metadata` when agent calls `accept`, `edit`, or `discard` via `PUT /api/tickets/{ticket}/ai/suggest-reply/{interaction}/outcome`

**Acceptance Tests:**
- `it('suggest reply endpoint returns a draft string')` — POST `/api/tickets/{id}/ai/suggest-reply` returns a non-empty `suggestion` string
- `it('suggestion is logged as ai interaction')` — `ai_interactions` has row with type `suggested_reply`
- `it('suggestion is blocked when ai actions limit reached')` — when `usage_records.quantity >= plan.max_ai_actions_per_month`, endpoint returns 402
- `it('agent can record suggestion was accepted')` — PUT outcome endpoint updates `ai_interactions.metadata` with `outcome: accepted`

---

### Phase 8.5 — Auto-Reply System

**Goal:** Automatically send AI-generated replies for eligible tickets based on company AI mode and safety rules.

**Files to create:**
- `app/Ai/Agents/AutoReplyAgent.php`
- `app/Jobs/GenerateAutoReplyJob.php`
- `app/Services/AI/AutoReplyEligibilityService.php`

**Tasks:**
- [ ] Create `AutoReplyEligibilityService` with `isEligible(Ticket, TicketMessage): bool` — checks: ai_mode allows auto-reply, ticket not critical, `human_handoff_requested = false`, usage limit not exceeded, message not containing blocked keywords (legal threats, cancellation with negative sentiment, etc.)
- [ ] Create `AutoReplyAgent` — system prompt includes company knowledge context (RAG, see Phase 9), ticket history; returns reply string + `confidence` float + `should_escalate` bool
- [ ] Create `GenerateAutoReplyJob` — calls eligibility check, calls agent, if `should_escalate` creates system message saying human will help, otherwise creates `TicketMessage` with type `ai` and dispatches `AiResponseCompleted`
- [ ] Dispatch `GenerateAutoReplyJob` from `ConversationService::handleCustomerMessage()` when AI mode allows it

**Acceptance Tests:**
- `it('auto reply is not sent when human handoff is requested')` — ticket with `human_handoff_requested = true` fails eligibility check
- `it('auto reply is not sent for critical tickets')` — ticket with critical priority fails eligibility check
- `it('auto reply is not sent when usage limit reached')` — company at `max_ai_actions_per_month` fails eligibility check
- `it('auto reply creates ai message on ticket')` — after eligible job dispatch, a `TicketMessage` with `message_type = ai` and `is_ai_generated = true` exists
- `it('auto reply is logged as ai interaction')` — `ai_interactions` has a row with type `auto_reply`
- `it('escalation creates system message instead of ai reply')` — when agent returns `should_escalate: true`, a system message is created

---

### Phase 8.6 — Ticket Summary Agent

**Goal:** Generate structured ticket summaries on demand and automatically on key events.

**Files to create:**
- `app/Ai/Agents/TicketSummaryAgent.php`
- `app/Jobs/GenerateTicketSummaryJob.php`
- `app/Http/Controllers/AI/TicketSummaryController.php`

**Tasks:**
- [ ] Create `TicketSummaryAgent` — structured output: `problem`, `context`, `actions_taken`, `current_status`, `sentiment_summary`, `recommended_next_step` (all strings)
- [ ] Create `GenerateTicketSummaryJob` — calls agent with full message history, upserts `ticket_summaries` row, logs interaction
- [ ] Create `POST /api/tickets/{ticket}/ai/summary` endpoint — triggers job synchronously, returns summary
- [ ] Auto-dispatch `GenerateTicketSummaryJob` in `TicketService::close()` and `TicketService::assign()` (transfer)

**Acceptance Tests:**
- `it('summary agent returns all required structured fields')` — agent response has all six fields non-null
- `it('summary is persisted in ticket_summaries table')` — after POST `/api/tickets/{id}/ai/summary`, a `TicketSummary` row exists
- `it('summary is auto-generated when ticket is closed')` — closing a ticket dispatches `GenerateTicketSummaryJob`
- `it('summary is auto-generated on ticket transfer')` — reassigning ticket dispatches `GenerateTicketSummaryJob`
- `it('summary is logged as ai interaction')` — `ai_interactions` has row with type `ticket_summary`

---

### Phase 8.7 — AI Usage Limits Enforcement

**Goal:** Block AI actions when a company has exceeded their plan's monthly quota.

**Files to create:**
- `app/Services/AI/UsageLimitService.php`
- `app/Http/Middleware/CheckAiUsageLimit.php`

**Tasks:**
- [ ] Create `UsageLimitService` with `canPerform(Company, string $metric): bool` and `getRemainingQuota(Company, string $metric): int`
- [ ] `canPerform` reads `usage_records` for the current billing period and compares to `plans.*` limit
- [ ] Create `CheckAiUsageLimit` middleware that wraps AI endpoints and returns 402 when limit exceeded
- [ ] Apply `CheckAiUsageLimit` to all `/ai/*` sub-routes
- [ ] Notify admins via `AiUsageLimitApproachingNotification` when usage reaches 80% of limit (dispatched from `UpdateCompanyUsageJob`)

**Acceptance Tests:**
- `it('usage limit check returns true when under limit')` — company with 50/100 ai_actions returns `canPerform = true`
- `it('usage limit check returns false when at limit')` — company with 100/100 ai_actions returns `canPerform = false`
- `it('ai endpoints return 402 when limit exceeded')` — POST to any `/ai/` endpoint returns 402 when company is at limit
- `it('ticket workflow continues without ai when limit exceeded')` — agent can still reply to tickets manually after AI is blocked

---

## Phase 9 — Knowledge Base & RAG

### Phase 9.1 — Knowledge Categories & Articles

**Goal:** Allow Admins to create and manage a structured knowledge base.

**Files to create:**
- `app/Models/KnowledgeCategory.php`
- `app/Models/KnowledgeArticle.php`
- `database/migrations/create_knowledge_categories_table.php`
- `database/migrations/create_knowledge_articles_table.php`
- `app/Http/Controllers/KnowledgeCategoryController.php`
- `app/Http/Controllers/KnowledgeArticleController.php`
- `app/Http/Resources/KnowledgeArticleResource.php`
- `database/factories/KnowledgeArticleFactory.php`

**Tasks:**
- [ ] Create migrations for `knowledge_categories` and `knowledge_articles`
- [ ] Create `KnowledgeCategory` and `KnowledgeArticle` models with `BelongsToCompany` trait
- [ ] Create `KnowledgeArticleFactory` with states: `draft()`, `published()`, `archived()`
- [ ] Create CRUD endpoints for categories: `GET`, `POST`, `PUT`, `DELETE /api/knowledge/categories`
- [ ] Create CRUD endpoints for articles: `GET`, `POST`, `GET/{id}`, `PUT/{id}`, `DELETE/{id} /api/knowledge/articles`
- [ ] Create `POST /api/knowledge/articles/{article}/publish` — changes status to `published`, sets `published_at`, dispatches embedding job (Phase 9.3)
- [ ] Create `POST /api/knowledge/articles/{article}/reprocess` — re-triggers embedding job
- [ ] Enforce `max_knowledge_articles` plan limit on article creation

**Acceptance Tests:**
- `it('admin can create a knowledge article in draft status')` — POST `/api/knowledge/articles` creates article with `draft` status
- `it('admin can publish an article')` — POST `/api/knowledge/articles/{id}/publish` changes status to `published` and sets `published_at`
- `it('article creation is blocked when plan limit reached')` — creating article beyond plan limit returns 402
- `it('article list is scoped to company')` — articles from another company don't appear
- `it('archived articles are not returned in default list')` — default GET does not include archived articles

---

### Phase 9.2 — Document Upload & Processing

**Goal:** Allow Admins to upload documents that are processed into searchable knowledge chunks.

**Files to create:**
- `app/Models/KnowledgeDocument.php`
- `database/migrations/create_knowledge_documents_table.php`
- `app/Http/Controllers/KnowledgeDocumentController.php`
- `app/Jobs/ProcessUploadedDocumentJob.php`
- `app/Services/Knowledge/DocumentProcessor.php`
- `database/factories/KnowledgeDocumentFactory.php`

**Tasks:**
- [ ] Create `knowledge_documents` migration
- [ ] Create `KnowledgeDocument` model + factory with states: `pending()`, `processed()`, `failed()`
- [ ] Create `DocumentProcessor` service — dispatches sub-jobs: `ExtractDocumentTextJob` → `ChunkKnowledgeDocumentJob` → `GenerateKnowledgeEmbeddingsJob`
- [ ] Create `POST /api/knowledge/documents` upload endpoint — validates MIME type (pdf, docx, txt, md), validates file size against plan limit, stores file, creates `KnowledgeDocument`, dispatches `ProcessUploadedDocumentJob`
- [ ] Create `GET /api/knowledge/documents` and `GET /api/knowledge/documents/{document}` endpoints
- [ ] Create `POST /api/knowledge/documents/{document}/process` — re-triggers processing
- [ ] Handle PDF parse failures gracefully: set status to `processing_failed`, store error message

**Acceptance Tests:**
- `it('admin can upload a txt document')` — POST `/api/knowledge/documents` with TXT file creates document with `pending` status
- `it('document upload rejects non-supported mime types')` — uploading `.exe` returns 422
- `it('document upload rejects files exceeding plan storage limit')` — oversized file returns 422 with storage limit error
- `it('document processing updates status to processed')` — after `ProcessUploadedDocumentJob` runs, document status is `processed`
- `it('failed pdf processing sets status to processing_failed')` — corrupt PDF sets `processing_failed` status and `processing_error` message

---

### Phase 9.3 — Embedding Generation

**Goal:** Generate and store vector embeddings for all knowledge chunks.

**Files to create:**
- `app/Models/KnowledgeChunk.php`
- `database/migrations/create_knowledge_chunks_table.php`
- `app/Jobs/ChunkKnowledgeDocumentJob.php`
- `app/Jobs/GenerateKnowledgeEmbeddingsJob.php`
- `app/Services/Knowledge/KnowledgeChunker.php`
- `app/Services/Knowledge/EmbeddingService.php`
- `database/factories/KnowledgeChunkFactory.php`

**Tasks:**
- [ ] Enable `pgvector` extension in migration: `DB::statement('CREATE EXTENSION IF NOT EXISTS vector')`
- [ ] Create `knowledge_chunks` migration with `embedding vector(1536)` column using pgvector Blueprint macro
- [ ] Create `KnowledgeChunk` model + factory
- [ ] Create `KnowledgeChunker` service — splits text into chunks of 700–1000 tokens with 100-token overlap using `tiktoken` or a PHP equivalent
- [ ] Create `EmbeddingService` — calls `config('ai.models.embedding')` via Laravel AI SDK, returns float array, logs via `AiUsageLogger`
- [ ] Create `ChunkKnowledgeDocumentJob` — uses `KnowledgeChunker` to split extracted text, creates `KnowledgeChunk` rows
- [ ] Create `GenerateKnowledgeEmbeddingsJob` — for each chunk without embedding, calls `EmbeddingService` and updates the `embedding` column
- [ ] Set `last_embedded_at` on `knowledge_articles` and `knowledge_documents` after all chunks are embedded

**Acceptance Tests:**
- `it('chunker splits text into chunks within token range')` — 2000-token text produces chunks where each has `token_count` ≤ 1000
- `it('chunks have overlapping content between adjacent chunks')` — last 100 tokens of chunk N appear at start of chunk N+1
- `it('embedding job stores vector in knowledge_chunks')` — after `GenerateKnowledgeEmbeddingsJob`, all chunks for a document have non-null `embedding`
- `it('embedding generation is logged as ai interaction')` — `ai_interactions` has rows with type `embedding_generation`
- `it('knowledge chunks are scoped to company_id')` — chunk query with wrong company_id returns no results

---

### Phase 9.4 — RAG Query Engine

**Goal:** Retrieve relevant knowledge chunks and use them to generate grounded AI answers.

**Files to create:**
- `app/Services/Knowledge/RagService.php`
- `app/Ai/Agents/RagAnswerAgent.php`

**Tasks:**
- [ ] Create `RagService::retrieve(Company, string $query, int $limit = 5): Collection` — generates embedding for query, performs pgvector cosine similarity search filtered by `company_id` and visibility, returns top-N chunks above similarity threshold
- [ ] Add HNSW index in migration: `CREATE INDEX ON knowledge_chunks USING hnsw (embedding vector_cosine_ops)`
- [ ] Create `RagAnswerAgent` — structured output: `answer` (string), `confidence` (float), `should_escalate` (bool), `sources_used` (array of chunk IDs); SYSTEM_PROMPT enforces hallucination control rules from `docs/project-description.md` section 10.6
- [ ] Inject `RagService` results into `SuggestedReplyAgent` and `AutoReplyAgent` as context
- [ ] Store `sources_used` chunk IDs in `ai_interactions.metadata`
- [ ] Expose sources to agent via `GET /api/tickets/{ticket}/ai/similar-tickets` (see Phase 9.5)

**Acceptance Tests:**
- `it('rag retrieval returns chunks above similarity threshold')` — with seeded chunks, retrieval for a related query returns at least one chunk
- `it('rag retrieval is filtered by company_id')` — chunks from another company are never returned
- `it('rag retrieval respects visibility filter')` — chunks with `archived` visibility are excluded
- `it('rag agent returns should_escalate true when no relevant context found')` — agent with empty context returns `should_escalate: true`
- `it('sources used are stored in ai interaction metadata')` — after RAG answer, `ai_interactions.metadata` includes `sources_used` array

---

### Phase 9.5 — Similar Ticket Detection

**Goal:** Find previously resolved tickets similar to the current one using vector similarity.

**Files to create:**
- `app/Jobs/GenerateTicketEmbeddingJob.php`
- `app/Http/Controllers/AI/SimilarTicketsController.php`

**Tasks:**
- [ ] Add `embedding vector(1536)` column to `ticket_summaries` (or a `ticket_embeddings` helper table)
- [ ] Create `GenerateTicketEmbeddingJob` — called when a ticket is resolved; embeds the `TicketSummary.problem + context` text, stores vector in `knowledge_chunks` with `knowledge_source_type = resolved_ticket`
- [ ] Create `GET /api/tickets/{ticket}/ai/similar-tickets` endpoint — calls `RagService::retrieve()` with the current ticket's subject and first message as query, returns top 5 resolved tickets with similarity score and resolution summary
- [ ] Auto-dispatch `GenerateTicketEmbeddingJob` in `TicketService::close()` (after summary is generated)

**Acceptance Tests:**
- `it('resolved ticket is indexed as knowledge chunk after close')` — closing a ticket dispatches `GenerateTicketEmbeddingJob` and creates a `knowledge_chunks` row with source_type `resolved_ticket`
- `it('similar tickets endpoint returns resolved tickets by vector similarity')` — with seeded resolved tickets, GET `/api/tickets/{id}/ai/similar-tickets` returns results with `similarity` score
- `it('similar tickets are scoped to company')` — resolved tickets from another company are not returned
- `it('similar tickets only includes resolved or closed tickets')` — open tickets are not included in results

---

## Phase 10 — Plans, Usage & SaaS Polish

### Phase 10.1 — Usage Records & Subscription

**Goal:** Track all metered usage and link companies to their active subscription.

**Files to create:**
- `app/Models/Subscription.php`
- `app/Models/UsageRecord.php`
- `app/Models/UsageMetricType.php`
- `database/migrations/create_subscriptions_table.php`
- `database/migrations/create_usage_records_table.php`
- `app/Http/Controllers/UsageController.php`

**Tasks:**
- [ ] Create `subscriptions` and `usage_records` migrations
- [ ] Create `Subscription`, `UsageRecord`, `UsageMetricType` models
- [ ] `UpdateCompanyUsageJob` upserts `usage_records` (find by `company_id + metric_type + period_start`, insert or increment)
- [ ] Dispatch `UpdateCompanyUsageJob` from: ticket creation (tickets_created), message creation (messages_sent), document upload (documents_processed)
- [ ] Create `GET /api/usage` endpoint — returns current period usage vs. plan limits per metric, includes `percentage_used` for each metric
- [ ] Create `GET /api/plans` endpoint — returns all active plans with their limits

**Acceptance Tests:**
- `it('creates subscription on company registration')` — new company registration creates a `Subscription` on the Free plan
- `it('usage record increments on ticket creation')` — creating a ticket increments `tickets_created` for current period
- `it('usage endpoint returns all metrics with plan limits')` — GET `/api/usage` returns array with `used`, `limit`, `percentage_used` per metric
- `it('usage records are period-scoped')` — usage from last month does not affect current month count

---

### Phase 10.2 — Demo Seed Data

**Goal:** Generate a realistic demo environment for portfolio presentation.

**Files to create:**
- `database/seeders/DemoSeeder.php`
- `database/seeders/DemoTicketSeeder.php`
- `database/seeders/DemoKnowledgeSeeder.php`

**Tasks:**
- [ ] Create `DemoSeeder` — creates "Acme Cloud Services" on the Pro plan with 5 agents, 30 customers, 120 tickets in various states
- [ ] `DemoTicketSeeder` — creates tickets across all 7 categories (login, billing, cancellation, feature, bug, setup, integration) with varied sentiments, priorities, summaries, messages, and AI interactions
- [ ] `DemoKnowledgeSeeder` — creates 20 published knowledge articles and 5 processed documents with embedded chunks
- [ ] All demo tickets have non-null `priority_score`, `sentiment_score`, and at least one `TicketSummary`
- [ ] Register `DemoSeeder` as optional: `php artisan db:seed --class=DemoSeeder`

**Acceptance Tests:**
- `it('demo seeder creates expected record counts')` — after `DemoSeeder`, asserts: 5 agents, 30 customers, 120 tickets, 20 knowledge articles
- `it('demo tickets have varied sentiments')` — tickets include all 6 sentiment values
- `it('demo tickets have varied priorities')` — tickets include all 4 priority values
- `it('demo knowledge articles are published and have chunks')` — all 20 articles have at least one `KnowledgeChunk` with non-null `embedding`

---

### Phase 10.3 — API Rate Limiting & Security Hardening

**Goal:** Apply rate limiting and final security rules to all public and authenticated endpoints.

**Tasks:**
- [ ] Apply rate limiting to widget endpoints: 30 requests/min per IP
- [ ] Apply rate limiting to AI endpoints: 10 requests/min per company
- [ ] Apply rate limiting to auth endpoints (login, forgot-password): 5 requests/min per IP
- [ ] Validate that all tenant-owned model queries have `BelongsToCompany` global scope applied
- [ ] Add CORS configuration — allow `FRONTEND_URL` for API, allow any origin for widget config endpoint
- [ ] Add `X-Content-Type-Options`, `X-Frame-Options` response headers via middleware
- [ ] Audit all controller methods to ensure policies are applied (no unprotected endpoints)

**Acceptance Tests:**
- `it('widget endpoints are rate limited')` — exceeding 30 requests/min returns 429
- `it('login is rate limited after 5 attempts')` — 6th login attempt in 1 minute returns 429
- `it('cors allows frontend url on api routes')` — OPTIONS request from FRONTEND_URL returns correct Allow-Origin header
- `it('all ticket endpoints enforce policy')` — every ticket endpoint tested with wrong company user returns 403 or 404

---

### Phase 10.4 — Horizon & Queue Configuration

**Goal:** Configure Laravel Horizon to manage the named queues with appropriate worker allocation.

**Tasks:**
- [ ] Configure `config/horizon.php` with named queues: `default`, `ai`, `embeddings`, `documents`, `realtime`, `notifications`
- [ ] Assign jobs to appropriate queues via `$queue` property on each job class
- [ ] `GenerateAutoReplyJob` and `GenerateSuggestedReplyJob` → `ai` queue
- [ ] `GenerateKnowledgeEmbeddingsJob` and `GenerateTicketEmbeddingJob` → `embeddings` queue
- [ ] `ProcessUploadedDocumentJob`, `ChunkKnowledgeDocumentJob` → `documents` queue
- [ ] `MessageCreated`, `TicketCreated` broadcast events → `realtime` queue
- [ ] Verify `php artisan horizon` starts all queues and processes jobs

**Acceptance Tests:**
- `it('ai jobs are dispatched to ai queue')` — `Bus::fake()` asserts `GenerateAutoReplyJob::dispatch()` uses queue `ai`
- `it('embedding jobs are dispatched to embeddings queue')` — `Bus::fake()` asserts `GenerateKnowledgeEmbeddingsJob` uses queue `embeddings`
- `it('document jobs are dispatched to documents queue')` — `Bus::fake()` asserts `ProcessUploadedDocumentJob` uses queue `documents`

---

## Status Summary

| Phase | Title | Status |
|---|---|---|
| Phase 1.1 | Docker & Environment Setup | 🔄 Partial (Laravel installed, Sail/Docker not set up) |
| Phase 1.2 | Package Installation | ❌ Not started |
| Phase 1.3 | Lookup Tables | ❌ Not started |
| Phase 1.4 | Plans Seeder | ❌ Not started |
| Phase 2.1 | Authentication API | ❌ Not started |
| Phase 2.2 | Company Registration | ❌ Not started |
| Phase 2.3 | Tenant Middleware | ❌ Not started |
| Phase 2.4 | Role-Based Access Control | ❌ Not started |
| Phase 3.1 | Company Profile & Settings API | ❌ Not started |
| Phase 3.2 | User Invitation Flow | ❌ Not started |
| Phase 3.3 | Team Management | ❌ Not started |
| Phase 4.1 | Customer CRUD | ❌ Not started |
| Phase 4.2 | Customer Notes & Tags | ❌ Not started |
| Phase 5.1 | Ticket Migrations & Models | ❌ Not started |
| Phase 5.2 | Ticket CRUD & Inbox API | ❌ Not started |
| Phase 5.3 | Ticket Assignment & Status Changes | ❌ Not started |
| Phase 5.4 | Ticket Messages & Internal Notes | ❌ Not started |
| Phase 5.5 | Ticket Tags | ❌ Not started |
| Phase 6.1 | Reverb Configuration | ❌ Not started |
| Phase 6.2 | Ticket & Message Events | ❌ Not started |
| Phase 6.3 | Typing Indicators | ❌ Not started |
| Phase 7.1 | Widget Auth & Domain Validation | ❌ Not started |
| Phase 7.2 | Widget Conversation API | ❌ Not started |
| Phase 7.3 | Widget Real-Time Channel | ❌ Not started |
| Phase 8.1 | AI Interaction Logging | ❌ Not started |
| Phase 8.2 | Sentiment Analysis Agent | ❌ Not started |
| Phase 8.3 | Priority Scoring Service | ❌ Not started |
| Phase 8.4 | Suggested Reply Agent | ❌ Not started |
| Phase 8.5 | Auto-Reply System | ❌ Not started |
| Phase 8.6 | Ticket Summary Agent | ❌ Not started |
| Phase 8.7 | AI Usage Limits | ❌ Not started |
| Phase 9.1 | Knowledge Categories & Articles | ❌ Not started |
| Phase 9.2 | Document Upload & Processing | ❌ Not started |
| Phase 9.3 | Embedding Generation | ❌ Not started |
| Phase 9.4 | RAG Query Engine | ❌ Not started |
| Phase 9.5 | Similar Ticket Detection | ❌ Not started |
| Phase 10.1 | Usage Records & Subscription | ❌ Not started |
| Phase 10.2 | Demo Seed Data | ❌ Not started |
| Phase 10.3 | API Rate Limiting & Security | ❌ Not started |
| Phase 10.4 | Horizon & Queue Configuration | ❌ Not started |
