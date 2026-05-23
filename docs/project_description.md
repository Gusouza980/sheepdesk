# SheepDesk — AI Customer Support SaaS Project Plan

**Document type:** Final project planning document  
**Language:** English  
**Project name:** SheepDesk  
**Product type:** AI-powered customer support SaaS  
**Primary inspiration:** Zendesk-style support experience, with a cleaner and more modern identity  
**Main goal:** Portfolio-grade project built as if it were a commercial SaaS product  
**Author profile target:** Senior Full Stack Developer / Laravel Specialist / Tech Lead / AI & Process Automation  
**Last updated:** 2026-05-22

---

## 1. Executive Summary

SheepDesk is a multi-tenant AI-powered customer support platform inspired by Zendesk and Intercom, designed for companies that need a clean, organized, real-time support inbox with AI assistance.

The product starts with a website chat widget as the first support channel. Every conversation can become a ticket, and support agents can manage customer requests from a professional dashboard. Companies can decide whether the AI assistant should only suggest replies to human agents or automatically respond to customers when confidence and business rules allow it.

The core technical differentiators are:

- AI chatbot
- AI-suggested replies
- Automatic ticket summaries
- Sentiment classification
- Automatic ticket prioritization
- Streaming AI responses
- Embeddings
- RAG over company knowledge
- Vector-based ticket history
- Similar ticket detection
- AI usage limits by plan

Although the project is intended for portfolio purposes, the planning assumes a realistic SaaS architecture, including multi-tenancy, usage limits, AI cost tracking, tenant isolation, audit logs, deployment strategy, observability, and professional documentation.

---

## 2. Product Positioning

### 2.1 Product Vision

SheepDesk helps small and medium-sized companies provide faster, more consistent customer support by combining a real-time ticket inbox with AI-powered assistance.

The product should feel professional and commercially viable, not like a demo chatbot.

### 2.2 Product Promise

> “Centralize customer conversations, speed up support workflows, and use AI safely with your own company knowledge.”

### 2.3 Target Market

Initial target customers:

- SaaS companies
- Digital product businesses
- Small e-commerce stores
- Service companies
- Agencies
- Technical support teams
- Companies that need structured support but do not need a full enterprise helpdesk

### 2.4 Portfolio Positioning

For recruiters, SheepDesk should demonstrate:

- Laravel API architecture
- React SPA architecture
- SaaS multi-tenancy
- PostgreSQL and pgvector usage
- Redis queues and caching
- WebSockets with Laravel Reverb
- AI integration beyond simple chat
- RAG architecture
- Cost-aware AI implementation
- Clean product thinking
- Real-world software engineering decisions

---

## 3. Final Product Decisions

| Area | Decision |
|---|---|
| Project name | SheepDesk |
| Product type | Multi-tenant AI support SaaS |
| Backend | Laravel API |
| Frontend | React + Vite |
| Widget | Separate Vite package compiled as embeddable script |
| Database | PostgreSQL |
| Vector storage | pgvector |
| Cache and queues | Redis |
| Real-time communication | Laravel Reverb |
| AI provider | OpenAI API |
| Deployment target | DigitalOcean with EasyPanel |
| Main channel for MVP | Website chat widget |
| Language | Portuguese only in runtime product experience |
| Documentation language | English |
| AI behavior | Configurable per company: suggestions only, auto-reply, or hybrid |
| RAG sources | Knowledge articles, uploaded documents, resolved ticket summaries |
| README strategy | One recruiter-focused README and one sales-focused README |
| UI direction | Zendesk-inspired, clean, professional, organized, with original identity |

---

## 4. Scope Strategy

SheepDesk should be built in a way that looks like a real SaaS product, but the MVP must be controlled enough to finish and present well.

### 4.1 MVP Goal

Build a working product where a company can:

1. Register and configure its account.
2. Add support agents.
3. Install a website chat widget.
4. Receive customer conversations as tickets.
5. Reply in real time.
6. Use AI for suggested replies.
7. Use AI for automatic replies when enabled.
8. Upload documents and create knowledge articles.
9. Use RAG to answer based on internal knowledge.
10. Track AI usage by plan.
11. View basic support and AI metrics.

### 4.2 Non-Goals for MVP

The following features should not be included in the first public version:

- WhatsApp integration
- Instagram integration
- Email ticket ingestion
- Mobile app
- Advanced SLA engine
- Real billing integration
- Marketplace integrations
- Advanced automation builder
- Multi-language support
- Voice support
- Full enterprise compliance module

---

## 5. User Roles

### 5.1 System-Level Roles

These roles exist inside each tenant/company.

| Role | Description |
|---|---|
| Owner | Main company owner; manages subscription, users, AI settings, and company settings |
| Admin | Manages users, knowledge base, tickets, and operational settings |
| Supervisor | Monitors agents, queues, reports, ticket quality, and escalations |
| Agent | Handles assigned tickets and conversations |
| Viewer | Read-only access to tickets, reports, and customers |

### 5.2 Public User

The public user is the customer who accesses the company website and opens a chat through the SheepDesk widget.

The customer does not need a full account in the MVP.

---

## 6. Core Modules

## 6.1 Authentication and Tenant Access

### Features

- Login
- Logout
- Password reset
- Authenticated user profile
- Company selection
- Tenant-aware session
- User invitation flow
- Role-based authorization
- Permission-based access control

### Recommended Implementation

- Laravel Sanctum for SPA authentication
- Cookie-based authentication for first-party dashboard
- API token or signed public key for widget access
- Laravel Policies for resource access
- Spatie Laravel Permission for roles and permissions

---

## 6.2 Multi-Tenancy

### Strategy

Use a single PostgreSQL database with tenant-scoped tables.

Every tenant-owned table should include:

```txt
company_id
```

Examples:

- users through company_user
- customers
- tickets
- ticket_messages
- knowledge_articles
- knowledge_documents
- knowledge_chunks
- ai_settings
- ai_interactions
- usage_records

### Why This Strategy

This strategy is ideal for this project because:

- It is easier to implement than database-per-tenant.
- It is realistic for early-stage SaaS.
- It keeps deployment simpler on DigitalOcean + EasyPanel.
- It works well with PostgreSQL, pgvector, and standard Laravel tooling.
- It still demonstrates strong SaaS architecture when implemented correctly.

### Tenant Resolution

The active tenant can be resolved through:

- authenticated dashboard company context;
- subdomain in the future;
- public widget key for widget requests.

### Tenant Safety Rules

- Every tenant-owned model must have `company_id`.
- All queries must be tenant-scoped.
- Policies must validate tenant ownership.
- Background jobs must receive `company_id`.
- Vector searches must filter by `company_id`.
- Public widget requests must validate the company public key and allowed domains.

---

## 6.3 Company Management

### Features

- Company profile
- Logo
- Brand color
- Public widget key
- Allowed widget domains
- Support business hours
- Out-of-office message
- AI assistant name
- AI assistant avatar
- AI behavior mode
- Active plan
- Usage dashboard

### Important Fields

```txt
companies
- id
- name
- slug
- public_key
- logo_path
- primary_color
- timezone
- locale
- created_at
- updated_at

company_settings
- id
- company_id
- allowed_domains
- business_hours
- out_of_office_message
- widget_welcome_message
- widget_bot_name
- widget_avatar_path
- created_at
- updated_at
```

---

## 6.4 User and Team Management

### Features

- Invite users
- Assign roles
- Create teams
- Assign agents to teams
- Assign tickets to teams
- View agent availability
- View assigned tickets

### Suggested Teams

Default teams created by seeders:

- Support
- Technical Support
- Billing
- Sales
- Customer Success

---

## 6.5 Customer Management

### Features

- Automatic customer creation from widget
- Customer profile
- Contact information
- Ticket history
- Tags
- Internal notes
- Sentiment history
- Similar recurring issues
- Last interaction timestamp

### Important Fields

```txt
customers
- id
- company_id
- name
- email
- phone
- external_id
- metadata
- last_seen_at
- created_at
- updated_at
```

---

## 6.6 Ticket Management

### Features

- Automatic ticket creation from widget conversation
- Manual ticket creation from dashboard
- Ticket assignment
- Team assignment
- Status management
- Priority management
- Sentiment display
- Internal notes
- Tags
- Customer history
- AI summary
- AI suggested replies
- AI similar tickets panel
- Ticket close/reopen flow

### Ticket Statuses

```txt
open
in_progress
waiting_customer
waiting_internal
resolved
closed
```

### Ticket Priorities

```txt
low
medium
high
critical
```

### Ticket Sentiments

```txt
positive
neutral
negative
angry
urgent
churn_risk
```

### Important Fields

```txt
tickets
- id
- company_id
- customer_id
- assigned_user_id
- team_id
- protocol_number
- subject
- status
- priority
- priority_score
- sentiment
- sentiment_score
- source
- ai_mode_used
- summary
- first_response_at
- last_message_at
- resolved_at
- closed_at
- created_at
- updated_at
```

---

## 6.7 Ticket Messages

### Message Types

```txt
customer
agent
ai
system
internal_note
```

### Features

- Customer messages
- Agent replies
- AI replies
- System messages
- Internal notes
- Streaming message state
- Message metadata
- Optional attachment support after MVP

### Important Fields

```txt
ticket_messages
- id
- company_id
- ticket_id
- sender_type
- sender_id
- message_type
- content
- is_internal
- is_ai_generated
- ai_interaction_id
- streaming_status
- metadata
- created_at
- updated_at
```

---

## 7. Real-Time Architecture

### 7.1 Technology

Use Laravel Reverb with Laravel Echo on the React frontend.

### 7.2 Real-Time Events

```txt
TicketCreated
TicketUpdated
TicketAssigned
TicketClosed
MessageCreated
MessageUpdated
AgentTyping
CustomerTyping
AiResponseStarted
AiResponseChunkReceived
AiResponseCompleted
AiResponseFailed
TicketPriorityChanged
TicketSentimentChanged
```

### 7.3 Channels

```txt
private-company.{companyId}
private-ticket.{ticketId}
presence-company.{companyId}.agents
private-agent.{agentId}
public-widget.{conversationId}
```

### 7.4 Real-Time UX Requirements

The dashboard should update without refresh when:

- a new ticket is created;
- a customer sends a message;
- an agent replies;
- AI starts typing;
- AI finishes a response;
- ticket priority changes;
- sentiment changes;
- ticket is assigned;
- ticket is closed.

---

## 8. Website Chat Widget

### 8.1 Decision

The widget will be a separate Vite package inside the monorepo, compiled as an embeddable JavaScript bundle.

### 8.2 Why a Separate Widget Package

This makes the product feel more like a real SaaS and improves portfolio value.

Advantages:

- Independent build
- Smaller bundle
- Embeddable in any website
- Versioned script
- Public installation snippet
- Clear product architecture

### 8.3 Example Installation Snippet

```html
<script
  src="https://app.sheepdesk.dev/widget/sheepdesk-widget.js"
  data-company-key="company_public_key">
</script>
```

### 8.4 Widget Features

- Floating chat button
- Welcome message
- Customer identification form
- New conversation creation
- Message history
- Real-time messages
- AI streaming response display
- Human handoff message
- Company branding
- Out-of-office message
- Basic domain validation

### 8.5 Widget Configuration

The company should be able to configure:

- primary color;
- logo;
- assistant name;
- welcome message;
- placeholder text;
- out-of-office message;
- whether AI is enabled in the widget;
- whether human handoff is allowed.

---

## 9. AI Strategy

## 9.1 AI Product Modes

Each company can choose one of the following AI modes:

### Mode 1: Suggestions Only

AI never replies directly to the customer.

It only helps the agent by generating:

- suggested replies;
- summaries;
- sentiment analysis;
- priority suggestions;
- similar ticket insights.

### Mode 2: Auto-Reply

AI can reply directly to the customer when:

- the RAG confidence is high;
- the topic is allowed;
- the company has enough usage quota;
- the customer has not requested a human;
- the ticket is not marked as critical.

### Mode 3: Hybrid

AI replies automatically only in selected situations:

- outside business hours;
- simple FAQ questions;
- first response while waiting for an agent;
- low-risk topics;
- high-confidence RAG matches.

This should be the recommended default for a commercial SaaS.

---

## 9.2 Model Selection Strategy

The goal is not to always use the most powerful model. SheepDesk should use different models based on task complexity, cost, latency, and risk.

### Recommended Model Matrix

| Use Case | Recommended Model | Reason |
|---|---|---|
| Embeddings | `text-embedding-3-small` | Very low cost, enough for semantic search, 1536 dimensions by default |
| RAG customer answers | `gpt-5-mini` | Good balance between cost and quality; RAG context reduces need for flagship models |
| Suggested replies | `gpt-5-mini` | Needs natural, helpful, business-safe output |
| Ticket summaries | `gpt-5-mini` | Summaries require quality but not top-tier reasoning |
| Sentiment classification | `gpt-5-nano` | Simple classification task; low cost and fast |
| Priority classification | `gpt-5-nano` plus deterministic rules | Priority should be explainable and cost-efficient |
| Intent detection | `gpt-5-nano` | Short structured classification |
| Metadata extraction | `gpt-5-nano` | Cheap structured extraction |
| Complex escalation analysis | `gpt-5.4-mini` or configurable premium model | Use only for high-risk or enterprise workflows |
| Prompt debugging/admin tools | `gpt-5-mini` | Enough for internal tooling |
| Portfolio demo mode | `gpt-5-nano` or mocked responses | Keeps demo cost low |

### Practical Recommendation

For MVP:

```txt
Embeddings:
- text-embedding-3-small

Default generation:
- gpt-5-mini

Cheap classification:
- gpt-5-nano

Optional premium escalation:
- gpt-5.4-mini
```

### Why `gpt-5-mini` for RAG

For RAG-based customer support, the model receives internal knowledge chunks as context. That means the model is not expected to “know everything”; it mainly needs to:

- understand the user question;
- read retrieved context;
- produce a clear answer;
- avoid inventing information;
- follow the company tone;
- decide when to escalate.

A strong mini model is enough for this use case in most cases.

### Why `gpt-5-nano` for Classifications

Sentiment, priority, intent detection, and metadata extraction are short structured tasks. They usually do not require deep reasoning.

Using a nano model here reduces cost and latency.

### Model Configuration Layer

Models should not be hardcoded across the codebase.

Create a config file:

```php
return [
    'models' => [
        'embedding' => env('OPENAI_EMBEDDING_MODEL', 'text-embedding-3-small'),
        'default_generation' => env('OPENAI_DEFAULT_MODEL', 'gpt-5-mini'),
        'classification' => env('OPENAI_CLASSIFICATION_MODEL', 'gpt-5-nano'),
        'premium' => env('OPENAI_PREMIUM_MODEL', 'gpt-5.4-mini'),
    ],
];
```

This makes the project easier to update when model pricing or availability changes.

---

## 9.3 AI Usage Logging

Every AI request should be logged.

### Fields

```txt
ai_interactions
- id
- company_id
- ticket_id
- user_id
- type
- model
- input_tokens
- output_tokens
- total_tokens
- estimated_cost
- prompt_version
- request_payload_hash
- response_payload_hash
- success
- error_message
- metadata
- created_at
```

### Interaction Types

```txt
suggested_reply
auto_reply
ticket_summary
sentiment_analysis
priority_analysis
intent_detection
rag_answer
embedding_generation
document_chunking
similar_ticket_search
```

---

## 9.4 AI Cost Control

AI usage must be controlled by plan.

### Track

- input tokens;
- output tokens;
- embeddings tokens;
- AI requests;
- auto-replies;
- suggested replies;
- document processing operations;
- storage used by uploaded documents.

### Enforce

- monthly AI token limit;
- monthly auto-reply limit;
- monthly document processing limit;
- maximum document size;
- maximum number of knowledge articles;
- maximum number of agents;
- maximum number of tickets.

### Product Rule

When a company reaches the limit:

- suggestions may be disabled;
- auto-replies may be disabled;
- users should see a clear message;
- admins should see upgrade messaging;
- support ticket flow must still work without AI.

---

## 10. RAG Architecture

## 10.1 RAG Sources

The RAG system should retrieve context from:

1. Published knowledge articles
2. Uploaded documents
3. Resolved ticket summaries
4. Approved solution notes

### Source Visibility

Each source should define visibility:

```txt
public
internal
ai_only
archived
```

The AI should only use sources allowed for the current context.

---

## 10.2 RAG Flow

```txt
Customer message
   ↓
Generate query embedding
   ↓
Search knowledge_chunks using pgvector
   ↓
Filter by company_id and visibility
   ↓
Rank chunks by similarity and metadata
   ↓
Build compact context
   ↓
Generate answer with source-aware prompt
   ↓
Stream answer to widget or dashboard
   ↓
Save answer and used sources
   ↓
Log usage and cost
```

---

## 10.3 Chunking Strategy

### Recommended Defaults

```txt
Chunk size: 700–1,000 tokens
Overlap: 100–150 tokens
Max retrieved chunks: 4–6
Minimum similarity threshold: configurable
```

### Why This Works

This is enough for FAQs, policies, support articles, and most uploaded documents. It keeps prompts smaller and reduces cost.

---

## 10.4 Knowledge Chunks Table

```txt
knowledge_chunks
- id
- company_id
- source_type
- source_id
- title
- content
- chunk_index
- embedding vector(1536)
- token_count
- visibility
- metadata
- created_at
- updated_at
```

The vector dimension should match the selected embedding model. For `text-embedding-3-small`, the default embedding dimension is 1536.

---

## 10.5 Source Citation in AI Answers

For customer-facing auto-replies, source citation should be configurable.

Recommended behavior:

- For internal agent suggestions: always show sources in the UI.
- For customer auto-replies: optionally show source title, but avoid technical citation formatting.
- For admin debugging: show retrieved chunks, similarity score, and source metadata.

---

## 10.6 Hallucination Control

The AI prompt should explicitly say:

- answer only using the provided context when the question is knowledge-based;
- if the answer is not in the context, say that a human agent will help;
- do not invent policies, prices, deadlines, guarantees, or legal claims;
- ask a clarifying question when the request is ambiguous;
- escalate when confidence is low.

---

## 11. Document Upload and Processing

## 11.1 Decision

Document processing will be implemented directly in Laravel when possible.

### Supported Formats for MVP

```txt
PDF
DOCX
TXT
MD
```

### Recommended Laravel/PHP Packages

```txt
smalot/pdfparser
phpoffice/phpword
league/commonmark
```

### Processing Flow

```txt
Upload file
   ↓
Validate file size and MIME type
   ↓
Store file
   ↓
Create knowledge_document record
   ↓
Dispatch ProcessUploadedDocumentJob
   ↓
Extract text
   ↓
Normalize text
   ↓
Split into chunks
   ↓
Generate embeddings
   ↓
Store chunks in knowledge_chunks
   ↓
Mark document as processed
```

### Fallback Rule

If a PDF cannot be parsed reliably, mark it as:

```txt
processing_failed
```

Then show an admin-friendly error:

> “This PDF could not be processed automatically. Try uploading a text-based PDF or copy the content into a knowledge article.”

No OCR should be included in MVP.

---

## 12. Ticket AI Features

## 12.1 Suggested Replies

### User Flow

1. Agent opens a ticket.
2. Agent clicks “Generate suggestion”.
3. Backend retrieves ticket context and RAG sources.
4. AI generates a reply.
5. Agent can edit, accept, regenerate, or discard.

### Stored Metrics

- accepted suggestion;
- edited suggestion;
- discarded suggestion;
- time saved estimate;
- source chunks used;
- model used;
- cost.

---

## 12.2 Automatic Replies

### Conditions

AI can auto-reply when:

- company AI mode allows it;
- ticket is not critical;
- customer has not requested human assistance;
- usage limits allow it;
- retrieved RAG context has acceptable similarity;
- topic is not blocked by company rules.

### Auto-Reply Safety

AI should not auto-reply to:

- legal threats;
- cancellation requests with negative sentiment;
- billing disputes above a threshold;
- angry customers;
- topics with insufficient knowledge context;
- messages containing sensitive information that requires human review.

---

## 12.3 Ticket Summaries

### Summary Format

```txt
Problem:
Customer issue in one or two sentences.

Context:
Relevant background and customer details.

Actions Taken:
What has already been done.

Current Status:
What is pending.

Sentiment:
Current customer sentiment.

Recommended Next Step:
What the agent should do next.
```

### When to Generate

- Manually by agent
- Automatically on ticket transfer
- Automatically before closing
- Automatically after a message threshold

---

## 12.4 Sentiment Analysis

### Output Format

```json
{
  "sentiment": "negative",
  "score": 0.82,
  "confidence": 0.91,
  "reason": "The customer is frustrated and mentions repeated unresolved attempts."
}
```

### Sentiment Labels

```txt
positive
neutral
negative
angry
urgent
churn_risk
```

---

## 12.5 Priority Scoring

Priority should not depend only on AI.

Use a hybrid approach:

```txt
Deterministic rules + AI classification
```

### Example Score Rules

| Signal | Score |
|---|---:|
| Negative sentiment | +20 |
| Angry sentiment | +30 |
| Churn risk | +35 |
| Customer mentions cancellation | +35 |
| SLA close to breach | +30 |
| No answer for long period | +25 |
| High-value plan customer | +20 |
| Repeated issue | +15 |
| Billing issue | +10 |
| Technical outage keyword | +25 |

### Score Mapping

| Score | Priority |
|---:|---|
| 0–30 | Low |
| 31–60 | Medium |
| 61–85 | High |
| 86–100 | Critical |

The UI should explain why the ticket received its priority.

---

## 12.6 Similar Tickets

### Feature

Inside the ticket sidebar, show previous resolved tickets with similar context.

### Search Sources

- resolved ticket summaries;
- approved resolution notes;
- final ticket solution fields.

### UI Example

```txt
Similar resolved cases

#1248 — Login reset email not received
Similarity: 91%
Resolution: Support manually resent reset link and corrected customer email.

#1197 — Password recovery issue
Similarity: 86%
Resolution: Customer domain was blocking transactional emails.
```

---

## 13. Plans and Usage Limits

## 13.1 Plan Strategy

Billing can be simulated in MVP. The product should still have real plan records, usage tracking, and limit enforcement.

### Plans

#### Free

- 2 agents
- 100 tickets/month
- 100 AI actions/month
- 10 knowledge articles
- No document upload
- Basic widget

#### Starter

- 5 agents
- 1,000 tickets/month
- 2,000 AI actions/month
- 100 knowledge articles
- 100 MB document storage
- AI suggestions
- Basic RAG

#### Pro

- 20 agents
- 10,000 tickets/month
- 20,000 AI actions/month
- 1 GB document storage
- Auto-replies
- Similar tickets
- Dashboard
- Advanced AI settings

#### Business

- Custom users
- Custom ticket volume
- Custom AI limits
- Advanced reports
- Priority support
- API access
- Webhooks

---

## 13.2 Usage Records

```txt
usage_records
- id
- company_id
- metric
- quantity
- period_start
- period_end
- metadata
- created_at
```

### Metrics

```txt
tickets_created
messages_sent
ai_requests
ai_input_tokens
ai_output_tokens
embedding_tokens
auto_replies
suggested_replies
documents_processed
storage_mb_used
```

---

## 13.3 Limit Enforcement

Implement a `UsageLimitService`.

Responsibilities:

- check if action is allowed;
- increment usage;
- return remaining quota;
- block actions when required;
- notify admins when usage is close to limit.

---

## 14. Frontend Application

## 14.1 Apps

The repository should include:

```txt
apps/api        Laravel API
apps/web        React + Vite dashboard and landing page
apps/widget     React + Vite embeddable widget
docs            Technical and product documentation
```

---

## 14.2 Dashboard UI Structure

### Main Navigation

- Dashboard
- Inbox
- Customers
- Knowledge Base
- Documents
- AI Settings
- Reports
- Team
- Plan & Usage
- Settings

### Inbox Layout

```txt
Left sidebar:
- Filters
- Teams
- Status
- Priority
- Sentiment

Middle column:
- Ticket list

Main area:
- Conversation

Right sidebar:
- Customer details
- AI summary
- Similar tickets
- Sentiment
- Priority explanation
- RAG sources
```

---

## 14.3 Design Direction

The UI should be:

- clean;
- professional;
- organized;
- neutral;
- accessible;
- fast;
- spacious;
- not visually overloaded.

### Visual Identity

Suggested style:

- light-first interface;
- optional dark mode later;
- neutral background;
- soft borders;
- subtle shadows;
- clear typography;
- professional blue/green accent or custom SheepDesk accent;
- badges for status, sentiment, and priority.

---

## 14.4 Frontend Packages

```txt
react
typescript
vite
react-router-dom
@tanstack/react-query
axios
zod
react-hook-form
zustand
tailwindcss
shadcn/ui
lucide-react
recharts
framer-motion
laravel-echo
pusher-js
```

---

## 15. Backend Architecture

## 15.1 Laravel Packages

```txt
laravel/sanctum
laravel/reverb
laravel/horizon
spatie/laravel-permission
spatie/laravel-activitylog
spatie/laravel-query-builder
spatie/laravel-data
openai-php/laravel
smalot/pdfparser
phpoffice/phpword
league/commonmark
```

---

## 15.2 Suggested Laravel Structure

```txt
app/
  Actions/
  Data/
  Enums/
  Events/
  Http/
    Controllers/
    Requests/
    Resources/
  Jobs/
  Models/
  Policies/
  Services/
    AI/
    Billing/
    Knowledge/
    Realtime/
    Tenancy/
    Tickets/
  Support/
```

---

## 15.3 Service Layer

Important services:

```txt
TenantResolver
TicketService
MessageService
AIOrchestrator
OpenAIClient
RagService
EmbeddingService
KnowledgeChunker
DocumentProcessor
UsageLimitService
PriorityScoringService
SentimentAnalysisService
WidgetAuthService
```

---

## 16. API Design

## 16.1 Authentication

```txt
POST /api/auth/login
POST /api/auth/logout
GET  /api/auth/me
POST /api/auth/forgot-password
POST /api/auth/reset-password
```

## 16.2 Companies

```txt
GET  /api/company
PUT  /api/company
GET  /api/company/settings
PUT  /api/company/settings
```

## 16.3 Users and Teams

```txt
GET    /api/users
POST   /api/users/invite
PUT    /api/users/{user}
DELETE /api/users/{user}

GET    /api/teams
POST   /api/teams
PUT    /api/teams/{team}
DELETE /api/teams/{team}
```

## 16.4 Tickets

```txt
GET  /api/tickets
POST /api/tickets
GET  /api/tickets/{ticket}
PUT  /api/tickets/{ticket}
POST /api/tickets/{ticket}/assign
POST /api/tickets/{ticket}/close
POST /api/tickets/{ticket}/reopen
```

## 16.5 Messages

```txt
GET  /api/tickets/{ticket}/messages
POST /api/tickets/{ticket}/messages
POST /api/tickets/{ticket}/internal-notes
```

## 16.6 AI

```txt
POST /api/tickets/{ticket}/ai/suggest-reply
POST /api/tickets/{ticket}/ai/summary
POST /api/tickets/{ticket}/ai/analyze-sentiment
POST /api/tickets/{ticket}/ai/analyze-priority
GET  /api/tickets/{ticket}/ai/similar-tickets
```

## 16.7 Knowledge Base

```txt
GET    /api/knowledge/articles
POST   /api/knowledge/articles
GET    /api/knowledge/articles/{article}
PUT    /api/knowledge/articles/{article}
DELETE /api/knowledge/articles/{article}
POST   /api/knowledge/articles/{article}/publish
POST   /api/knowledge/articles/{article}/reprocess
```

## 16.8 Documents

```txt
GET  /api/knowledge/documents
POST /api/knowledge/documents
GET  /api/knowledge/documents/{document}
POST /api/knowledge/documents/{document}/process
```

## 16.9 Widget Public API

```txt
GET  /api/widget/config/{publicKey}
POST /api/widget/conversations
GET  /api/widget/conversations/{conversation}
POST /api/widget/conversations/{conversation}/messages
GET  /api/widget/conversations/{conversation}/messages
```

---

## 17. Background Jobs

## 17.1 Queues

```txt
default
ai
embeddings
documents
realtime
notifications
```

## 17.2 Jobs

```txt
ProcessUploadedDocumentJob
ExtractDocumentTextJob
ChunkKnowledgeDocumentJob
GenerateKnowledgeEmbeddingsJob
GenerateTicketSummaryJob
AnalyzeTicketSentimentJob
AnalyzeTicketPriorityJob
GenerateSuggestedReplyJob
GenerateAutoReplyJob
GenerateTicketEmbeddingJob
UpdateCompanyUsageJob
```

## 17.3 Queue Monitoring

Use Laravel Horizon to monitor:

- failed jobs;
- throughput;
- runtime;
- AI processing delays;
- document processing failures;
- embedding generation volume.

---

## 18. Database Model Overview

## 18.1 Main Tables

```txt
companies
company_settings
users
company_user
teams
team_user
customers
tickets
ticket_messages
ticket_notes
ticket_tags
tags
knowledge_categories
knowledge_articles
knowledge_documents
knowledge_chunks
ticket_summaries
ai_settings
ai_interactions
plans
subscriptions
usage_records
webhook_events
activity_log
```

---

## 18.2 PostgreSQL Extensions

Required:

```sql
CREATE EXTENSION IF NOT EXISTS vector;
```

Optional:

```sql
CREATE EXTENSION IF NOT EXISTS unaccent;
CREATE EXTENSION IF NOT EXISTS pg_trgm;
```

---

## 18.3 Vector Indexing

For MVP, start with exact search or a simple vector index.

Later, add approximate nearest neighbor indexing if needed.

Possible index types:

```txt
ivfflat
hnsw
```

Use filters by `company_id` before or during vector search.

---

## 19. Security and Privacy

## 19.1 Security Requirements

- Tenant isolation
- Policies on all tenant-owned resources
- API rate limiting
- Widget domain allowlist
- Signed public widget sessions
- Upload MIME validation
- File size limits
- Malware scanning later, not MVP
- AI prompt injection mitigation
- AI output moderation rules
- Sensitive data masking in logs
- Audit logs for important actions

---

## 19.2 AI Security Rules

The AI must not:

- invent company policies;
- expose internal notes to customers;
- expose private source chunks;
- answer using another tenant's data;
- reveal prompts or hidden instructions;
- override ticket rules;
- promise refunds, deadlines, or legal outcomes unless explicitly present in the knowledge base.

---

## 19.3 LGPD-Oriented Features

Even for portfolio, include basic privacy controls:

- export customer conversation history;
- delete customer record;
- anonymize customer record;
- configure message retention;
- mark sensitive notes;
- restrict AI logs visibility.

---

## 20. Deployment Plan

## 20.1 Target Platform

DigitalOcean VPS managed through EasyPanel.

## 20.2 Services

```txt
api        Laravel application
web        React dashboard/landing static build
widget     Static widget build
postgres   PostgreSQL with pgvector
redis      Redis
reverb     Laravel Reverb process
horizon    Laravel Horizon worker
scheduler  Laravel scheduler
nginx      Reverse proxy handled by EasyPanel
```

## 20.3 Environment Variables

```txt
APP_NAME=SheepDesk
APP_ENV=production
APP_URL=https://api.sheepdesk.dev
FRONTEND_URL=https://sheepdesk.dev

DB_CONNECTION=pgsql
REDIS_CLIENT=phpredis

BROADCAST_CONNECTION=reverb
QUEUE_CONNECTION=redis
CACHE_STORE=redis

OPENAI_API_KEY=
OPENAI_EMBEDDING_MODEL=text-embedding-3-small
OPENAI_DEFAULT_MODEL=gpt-5-mini
OPENAI_CLASSIFICATION_MODEL=gpt-5-nano
OPENAI_PREMIUM_MODEL=gpt-5.4-mini

REVERB_APP_ID=
REVERB_APP_KEY=
REVERB_APP_SECRET=
REVERB_HOST=
REVERB_PORT=
REVERB_SCHEME=https
```

---

## 20.4 Production Processes

Run separately:

```txt
php-fpm / Laravel API
php artisan horizon
php artisan reverb:start
php artisan schedule:work
```

In EasyPanel, configure services/processes for:

- API
- Horizon
- Reverb
- Scheduler

---

## 21. Observability

### Tools

- Laravel logs
- Horizon dashboard
- Sentry
- OpenAI usage dashboard
- Custom AI usage logs
- Database slow query logs

### Track

- API errors
- failed jobs
- average AI latency
- average RAG retrieval time
- vector search time
- WebSocket connection errors
- AI cost by company
- AI cost by feature
- document processing failures

---

## 22. Testing Strategy

## 22.1 Backend Tests

Use Pest or PHPUnit.

Test areas:

- tenant isolation;
- authentication;
- permissions;
- ticket creation;
- message sending;
- widget public endpoints;
- AI usage limits;
- RAG retrieval filtering;
- document processing;
- priority scoring;
- sentiment parsing;
- WebSocket event dispatching.

## 22.2 Frontend Tests

Use:

```txt
Vitest
React Testing Library
Playwright
```

Test areas:

- login;
- inbox filters;
- ticket view;
- message sending;
- AI suggestion flow;
- knowledge base CRUD;
- widget conversation flow.

## 22.3 AI Testing

Use fixtures and snapshots.

Test:

- prompt outputs with mocked model responses;
- JSON schema validation;
- fallback behavior;
- low-confidence RAG;
- missing context;
- usage limit blocking.

---

## 23. Development Roadmap

## Phase 1 — Foundation

### Goal

Create the technical foundation.

### Deliverables

- Monorepo setup
- Laravel API
- React + Vite dashboard
- React + Vite widget package
- Docker local environment
- PostgreSQL
- Redis
- Sanctum authentication
- Base layout
- Company model
- Tenant middleware
- User/company relationship
- Roles and permissions

---

## Phase 2 — Support Inbox

### Goal

Build the core support workflow.

### Deliverables

- Customer CRUD
- Ticket CRUD
- Ticket statuses
- Ticket priorities
- Ticket messages
- Internal notes
- Ticket filters
- Ticket assignment
- Team assignment
- Inbox UI
- Ticket detail page

---

## Phase 3 — Real-Time Support

### Goal

Make support feel live.

### Deliverables

- Laravel Reverb setup
- Echo setup
- Private channels
- Presence channels
- Message events
- Ticket update events
- Typing indicators
- Real-time inbox updates
- Real-time conversation updates

---

## Phase 4 — Public Widget

### Goal

Allow companies to receive customer messages from their websites.

### Deliverables

- Embeddable widget build
- Public company config endpoint
- Domain validation
- Conversation creation
- Customer identification form
- Widget message list
- Widget real-time updates
- Widget branding options

---

## Phase 5 — AI Assistance

### Goal

Add practical AI features for agents.

### Deliverables

- AI settings per company
- OpenAI service layer
- Suggested replies
- Ticket summaries
- Sentiment analysis
- Priority analysis
- AI usage logs
- AI usage limits
- AI sidebar in ticket view

---

## Phase 6 — Knowledge Base and RAG

### Goal

Make AI answer using company knowledge.

### Deliverables

- Knowledge article CRUD
- Knowledge categories
- Article publishing
- Document upload
- Text extraction
- Chunking
- Embedding generation
- pgvector similarity search
- RAG answer generation
- Sources used by AI

---

## Phase 7 — Vector Ticket History

### Goal

Use past resolved tickets as operational intelligence.

### Deliverables

- Ticket summary embeddings
- Resolution notes
- Similar tickets search
- Similar ticket sidebar
- AI answer suggestions based on past cases
- Recurring issue detection

---

## Phase 8 — SaaS Packaging

### Goal

Make the project look like a real commercial SaaS.

### Deliverables

- Plans
- Simulated subscriptions
- Usage limits
- Usage dashboard
- Landing page
- Recruiter README
- Sales README
- Demo seed data
- Production deployment guide
- Screenshots and demo script

---

## 24. Demo Seed Data

Create seeders that generate a realistic demo environment.

### Demo Company

```txt
Company: Acme Cloud Services
Plan: Pro
Agents: 5
Customers: 30
Tickets: 120
Knowledge articles: 20
Documents: 5
```

### Demo Ticket Categories

- Login problems
- Billing questions
- Cancellation requests
- Feature questions
- Bug reports
- Account setup
- Integration issues

### Demo AI States

Seed tickets with:

- different sentiments;
- different priorities;
- generated summaries;
- similar tickets;
- used RAG sources;
- AI interactions;
- usage records.

This makes the portfolio demo much stronger.

---

## 25. Landing Page

The project should include a public landing page.

### Sections

1. Hero
2. Problem
3. Product overview
4. AI features
5. Real-time support
6. Knowledge base and RAG
7. Usage control
8. Plans
9. Demo CTA
10. Technical credibility section

### Hero Example

```txt
AI-powered support desk for teams that need faster, clearer customer conversations.
```

### CTA Examples

```txt
View Demo
Explore GitHub
See AI Features
```

---

## 26. README Strategy

Create two README files.

## 26.1 Recruiter-Focused README

Purpose:

- show engineering depth;
- explain architecture;
- highlight technical decisions;
- make the project easy to evaluate.

Filename:

```txt
README.md
```

Focus:

- problem solved;
- architecture;
- technologies;
- AI design;
- RAG flow;
- multi-tenancy;
- real-time communication;
- screenshots;
- setup instructions;
- demo credentials;
- roadmap.

## 26.2 Sales-Focused README

Purpose:

- present SheepDesk as a commercial SaaS product.

Filename:

```txt
README_SALES.md
```

Focus:

- customer pain;
- product value;
- features;
- plans;
- differentiators;
- AI benefits;
- usage control;
- security;
- ideal customers;
- commercial positioning.

---

## 27. Suggested Repository Structure

```txt
sheepdesk/
  apps/
    api/
      app/
      bootstrap/
      config/
      database/
      routes/
      tests/
    web/
      src/
        components/
        features/
        pages/
        routes/
        services/
        stores/
        types/
    widget/
      src/
        components/
        services/
        styles/
  docs/
    architecture.md
    ai-strategy.md
    rag-strategy.md
    deployment.md
    database-model.md
    api-reference.md
    product-roadmap.md
  README.md
  README_SALES.md
  docker-compose.yml
```

---

## 28. Portfolio Presentation Checklist

To make SheepDesk stand out to recruiters, include:

- production-like README;
- architecture diagram;
- screenshots;
- short demo video;
- seed data;
- deploy URL;
- GitHub repository;
- technical trade-off section;
- AI cost strategy;
- RAG explanation;
- WebSocket explanation;
- database schema overview;
- testing strategy;
- roadmap.

---

## 29. Commercial Presentation Checklist

To make SheepDesk look sellable, include:

- landing page;
- pricing plans;
- product screenshots;
- feature comparison;
- AI usage limits;
- security page;
- knowledge base explanation;
- demo account;
- business value messaging;
- FAQ section.

---

## 30. Key Technical Risks

| Risk | Mitigation |
|---|---|
| AI cost grows too fast | Usage limits, cheaper models for classification, logging |
| RAG gives weak answers | Better chunking, source thresholds, fallback to human |
| Tenant data leakage | Policies, global scopes, tests, company_id filters |
| WebSocket complexity | Start with simple events, then add presence/typing |
| PDF extraction fails | Restrict to text-based PDF and show clear errors |
| pgvector performance issues | Indexing, company filtering, chunk limits |
| UI scope grows too much | Keep MVP focused on inbox, widget, AI, RAG |
| Auto-reply risk | Hybrid mode by default and human fallback |
| Deployment complexity | Use EasyPanel services for API, Horizon, Reverb, Scheduler |

---

## 31. Final MVP Definition

The MVP is complete when:

- A company can sign in.
- A company can configure its AI behavior.
- A company can install a public widget.
- A customer can start a conversation through the widget.
- A ticket is created automatically.
- An agent can reply from the dashboard.
- Messages update in real time.
- AI can suggest replies.
- AI can auto-reply when enabled.
- AI can summarize tickets.
- AI can classify sentiment.
- AI can prioritize tickets.
- The company can create knowledge articles.
- The company can upload supported documents.
- The system generates embeddings.
- RAG uses company knowledge to answer.
- Similar resolved tickets can be shown.
- Usage is tracked by company and plan.
- The project has demo data.
- The project has recruiter and sales documentation.
- The project can be deployed on DigitalOcean with EasyPanel.

---

## 32. Recommended Implementation Order

1. Monorepo and Docker
2. Laravel API setup
3. React dashboard setup
4. Authentication
5. Multi-tenancy
6. Users and roles
7. Tickets and messages
8. Inbox UI
9. Reverb real-time events
10. Widget package
11. AI service layer
12. Suggested replies
13. Summaries, sentiment, priority
14. Knowledge base
15. Document processing
16. Embeddings and pgvector
17. RAG
18. Similar tickets
19. Plans and usage limits
20. Landing page
21. Documentation
22. Demo seed data
23. Deployment

---

## 33. External References to Verify During Implementation

Because model availability and pricing change over time, verify these sources before production launch:

- OpenAI API pricing
- OpenAI model documentation
- OpenAI embeddings guide
- Laravel Reverb documentation
- Laravel Broadcasting documentation
- Laravel Horizon documentation
- pgvector documentation

---

## 34. Final Recommendation

Build SheepDesk as a polished, realistic SaaS product, not as a simple AI demo.

The most important architectural decisions are:

- Use PostgreSQL + pgvector to keep relational and vector data together.
- Use `text-embedding-3-small` for low-cost embeddings.
- Use `gpt-5-mini` for RAG answers, suggested replies, and summaries.
- Use `gpt-5-nano` for cheap structured classification.
- Use Laravel Reverb for real-time support interactions.
- Keep AI behavior configurable per company.
- Track AI usage and enforce limits from the beginning.
- Build the widget as a separate embeddable product package.
- Include two README versions: one for recruiters and one for sales positioning.

SheepDesk should communicate the following message:

> This project proves the ability to design and build a real SaaS platform with Laravel, React, WebSockets, Redis, PostgreSQL, pgvector, RAG, and cost-aware AI integration.
