# SheepDesk — User Stories

**Scope:** MVP only (see planning doc section 31)  
**Last updated:** 2026-05-23

**User Types:**
- **Owner** — Main company account holder; manages subscription, users, and AI settings
- **Admin** — Manages users, knowledge base, tickets, and operational settings
- **Supervisor** — Monitors agents, queues, and reports
- **Agent** — Handles assigned tickets and conversations
- **Customer** — End-user contacting support through the chat widget

---

## 1. Authentication & Company Setup

### US-1.1: Company Registration
**As an** Owner  
**I want to** register my company on SheepDesk  
**So that** I can start configuring the platform and inviting my team

**Acceptance Criteria:**
- [ ] Registration form collects: company name, full name, email, and password
- [ ] Company record and Owner user account are created simultaneously
- [ ] Owner is automatically logged in after registration
- [ ] Owner is redirected to the company setup screen

**Expected Result:** Company account is created and ready for configuration.

---

### US-1.2: Login
**As a** registered user  
**I want to** log in with my email and password  
**So that** I can access the SheepDesk dashboard

**Acceptance Criteria:**
- [ ] Login form collects email and password
- [ ] Invalid credentials show a clear error message
- [ ] Successful login redirects user to the inbox
- [ ] Session is maintained via Laravel Sanctum cookie-based authentication

**Expected Result:** User is authenticated and lands on the dashboard.

---

### US-1.3: Logout
**As a** logged-in user  
**I want to** log out of SheepDesk  
**So that** my session is securely ended

**Acceptance Criteria:**
- [ ] Logout option available in the navigation
- [ ] Server-side session is invalidated on logout
- [ ] User is redirected to the login page

**Expected Result:** Session is terminated and user cannot access protected pages.

---

### US-1.4: Password Reset
**As a** user who forgot my password  
**I want to** receive a reset link by email  
**So that** I can regain access to my account

**Acceptance Criteria:**
- [ ] "Forgot password" link available on the login page
- [ ] Reset email is sent after submitting a valid email address
- [ ] Reset link expires after a set period
- [ ] User can set a new password using the reset link
- [ ] After reset, user is redirected to login

**Expected Result:** User regains account access securely.

---

### US-1.5: Company Profile Configuration
**As an** Owner  
**I want to** configure my company profile (name, logo, timezone, primary color)  
**So that** SheepDesk is correctly branded and localized for my team

**Acceptance Criteria:**
- [ ] Owner can update: company name, logo, timezone, and primary color
- [ ] Logo is stored and displayed in the dashboard and widget
- [ ] Changes are saved and reflected immediately

**Expected Result:** Company profile reflects accurate branding and locale settings.

---

### US-1.6: AI Behavior Mode Selection
**As an** Owner or Admin  
**I want to** choose the AI behavior mode for my company (Suggestions Only, Auto-Reply, or Hybrid)  
**So that** AI acts in a way that matches my team's support workflow

**Acceptance Criteria:**
- [ ] Three modes available: Suggestions Only, Auto-Reply, Hybrid
- [ ] Hybrid is presented as the recommended default
- [ ] Mode can be changed at any time and takes effect immediately
- [ ] In-progress conversations are not disrupted when mode changes

**Expected Result:** AI behavior mode is saved and respected across all new interactions.

---

## 2. User & Team Management

### US-2.1: Invite a Team Member
**As an** Owner or Admin  
**I want to** invite a team member by email and assign them a role  
**So that** they can access SheepDesk with the correct permissions

**Acceptance Criteria:**
- [ ] Owner/Admin provides email and selects a role (Admin, Supervisor, Agent, Viewer)
- [ ] Invited user receives an email with an invitation link
- [ ] Invitation link allows the user to set a password and complete registration
- [ ] Invited user is associated with the company after accepting
- [ ] Expired or already-used links are rejected with a clear message

**Expected Result:** New team member gains access with the assigned role.

---

### US-2.2: Edit or Remove a Team Member
**As an** Owner or Admin  
**I want to** change a team member's role or remove them from the company  
**So that** access permissions stay aligned with team changes

**Acceptance Criteria:**
- [ ] Owner/Admin can change any user's role
- [ ] Owner/Admin can deactivate or remove a user
- [ ] Removed users lose access immediately
- [ ] Owners cannot remove themselves or demote their own Owner role

**Expected Result:** User access is updated immediately upon change.

---

### US-2.3: Create and Manage Teams
**As an** Owner or Admin  
**I want to** create teams and assign agents to them  
**So that** tickets can be routed to the right group of agents

**Acceptance Criteria:**
- [ ] Admin can create a team with a name
- [ ] Admin can add or remove agents from a team
- [ ] Default teams are seeded on company creation: Support, Technical Support, Billing, Sales, Customer Success
- [ ] Teams can be renamed or deleted (only if they have no open tickets)

**Expected Result:** Teams are available for ticket assignment and routing.

---

## 3. Customer Management

### US-3.1: Automatic Customer Record Creation
**As the** system  
**I want to** automatically create a customer record when a new widget conversation starts  
**So that** customer history is always tracked without manual effort

**Acceptance Criteria:**
- [ ] Customer record created with name, email (if provided), and first-seen timestamp
- [ ] No duplicate records created if a customer with the same email already exists for the company
- [ ] New customer is linked to their first ticket

**Expected Result:** Customer record exists as soon as a conversation begins.

---

### US-3.2: View Customer Profile and Ticket History
**As an** Agent, Supervisor, or Admin  
**I want to** view a customer's profile and past ticket history  
**So that** I understand who I'm supporting and what issues they've had before

**Acceptance Criteria:**
- [ ] Profile displays: name, email, phone, tags, and last interaction timestamp
- [ ] Ticket history listed with subject, status, and date
- [ ] Sentiment history shown across recent tickets

**Expected Result:** Agent has full context about the customer before responding.

---

## 4. Ticket Management

### US-4.1: Automatic Ticket Creation from Widget
**As the** system  
**I want to** automatically create a ticket when a customer starts a conversation via the widget  
**So that** all support requests are tracked from the moment they are received

**Acceptance Criteria:**
- [ ] Ticket is created with source `widget` and linked to the customer record
- [ ] Ticket receives an auto-generated protocol number
- [ ] Default status: `open`; default priority: `medium`
- [ ] Ticket appears in the inbox immediately

**Expected Result:** Every widget conversation becomes a trackable ticket instantly.

---

### US-4.2: Manual Ticket Creation
**As an** Agent or Admin  
**I want to** manually create a ticket from the dashboard  
**So that** I can handle requests that arrive outside the widget (e.g., phone calls)

**Acceptance Criteria:**
- [ ] Agent can create a ticket with: subject, customer, status, and priority
- [ ] Customer can be selected from existing records or created on the spot
- [ ] New ticket appears immediately in the inbox

**Expected Result:** Manual ticket is created and ready for the agent to work on.

---

### US-4.3: View and Filter the Ticket Inbox
**As an** Agent or Supervisor  
**I want to** view all tickets and filter them by status, priority, sentiment, team, and assignee  
**So that** I can quickly find and prioritize the tickets I need to work on

**Acceptance Criteria:**
- [ ] Inbox shows: subject, customer, status badge, priority badge, sentiment badge, and last message timestamp
- [ ] Filters available: status, priority, sentiment, team, assigned agent
- [ ] Multiple filters can be combined
- [ ] Ticket list updates in real time when new tickets arrive or are updated

**Expected Result:** Agent can quickly identify and access relevant tickets.

---

### US-4.4: Assign a Ticket to an Agent or Team
**As an** Agent, Admin, or Supervisor  
**I want to** assign a ticket to a specific agent or team  
**So that** the right person is responsible for resolving it

**Acceptance Criteria:**
- [ ] Ticket can be assigned to any active agent in the company
- [ ] Ticket can also be assigned to a team
- [ ] Assignee receives a real-time notification
- [ ] Assignment is logged in the ticket timeline

**Expected Result:** Ticket ownership is clear and the assignee is notified.

---

### US-4.5: Change Ticket Status
**As an** Agent or Admin  
**I want to** change the status of a ticket  
**So that** the team always knows the current state of each request

**Acceptance Criteria:**
- [ ] Available statuses: `open`, `in_progress`, `waiting_customer`, `waiting_internal`, `resolved`, `closed`
- [ ] Status change is logged in the ticket timeline
- [ ] Changing to `resolved` or `closed` records a timestamp
- [ ] Real-time event is broadcast to the inbox on status change

**Expected Result:** Ticket status reflects its real current state at all times.

---

### US-4.6: Close and Reopen a Ticket
**As an** Agent or Admin  
**I want to** close a resolved ticket and reopen it if needed  
**So that** I can manage the full ticket lifecycle accurately

**Acceptance Criteria:**
- [ ] Agent can close a ticket with an optional closing note
- [ ] Closed tickets are grouped separately in the inbox
- [ ] Any team member can reopen a closed ticket
- [ ] Reopening changes status back to `open` and logs the event

**Expected Result:** Ticket lifecycle is correctly tracked from open to close and back if needed.

---

## 5. Ticket Messages & Conversation

### US-5.1: Send a Reply to a Customer
**As an** Agent  
**I want to** send a message to a customer from the ticket conversation view  
**So that** I can respond to their request in real time

**Acceptance Criteria:**
- [ ] Agent types and submits a reply from the conversation panel
- [ ] Message is saved with type `agent` and attributed to the sender
- [ ] Message appears immediately in the conversation
- [ ] Customer sees the message in the widget in real time

**Expected Result:** Customer receives the agent's reply instantly.

---

### US-5.2: Add an Internal Note
**As an** Agent or Supervisor  
**I want to** add an internal note to a ticket conversation  
**So that** I can communicate with colleagues without the customer seeing it

**Acceptance Criteria:**
- [ ] Internal notes are visually distinct from customer-facing messages
- [ ] Notes are not visible to the customer or shown in the widget
- [ ] Notes are saved with type `internal_note`
- [ ] Notes are visible to all internal users with ticket access

**Expected Result:** Team can coordinate internally within a ticket without the customer seeing it.

---

### US-5.3: View Full Message History
**As an** Agent or Supervisor  
**I want to** see the full message history of a ticket in chronological order  
**So that** I understand the complete conversation context

**Acceptance Criteria:**
- [ ] All message types displayed: customer, agent, AI, system, internal_note
- [ ] Internal notes are visually distinct
- [ ] Messages show timestamp and sender attribution
- [ ] Long conversations are paginated or lazily loaded

**Expected Result:** Agent has full visibility into every message exchanged on the ticket.

---

### US-5.4: See Typing Indicators
**As an** Agent  
**I want to** see when a customer is typing in real time  
**So that** I know a response is coming and can wait before replying

**Acceptance Criteria:**
- [ ] Typing indicator appears when the customer is composing a message
- [ ] Indicator disappears after the customer stops typing
- [ ] Customer sees a typing indicator when an agent is composing a reply

**Expected Result:** Both sides of the conversation know when the other is typing.

---

## 6. Real-Time Support

### US-6.1: Real-Time Inbox Updates
**As an** Agent or Supervisor  
**I want to** see the inbox update in real time  
**So that** I never need to refresh to see new or updated tickets

**Acceptance Criteria:**
- [ ] New tickets appear in the inbox without page reload
- [ ] Status, priority, and sentiment changes update in place
- [ ] Unread message count badge updates on the ticket list item
- [ ] Assignment changes are reflected in real time

**Expected Result:** Inbox always reflects the current state of all tickets without any manual refresh.

---

### US-6.2: Real-Time Conversation Updates
**As an** Agent  
**I want to** see new messages appear in the conversation in real time  
**So that** I can have a fluid, live exchange with the customer

**Acceptance Criteria:**
- [ ] Customer messages appear without page reload
- [ ] AI streaming replies render token by token in the conversation
- [ ] System events (assignment, status change) appear as timeline entries in real time

**Expected Result:** Conversation feels live, like a chat interface.

---

## 7. Website Chat Widget

### US-7.1: Embed the Widget on a Website
**As an** Owner or Admin  
**I want to** get a JavaScript snippet to embed the SheepDesk widget on my website  
**So that** customers can start conversations directly from my site

**Acceptance Criteria:**
- [ ] Installation snippet available in company settings
- [ ] Snippet loads the widget using the company's public key
- [ ] Widget only loads if the request origin is on the allowed domains list
- [ ] Snippet is simple enough to add without developer help

**Expected Result:** Widget loads correctly on authorized websites.

---

### US-7.2: Configure Allowed Widget Domains
**As an** Owner or Admin  
**I want to** define which domains are allowed to embed the widget  
**So that** the widget cannot be used on unauthorized websites

**Acceptance Criteria:**
- [ ] Owner/Admin can add, edit, and remove allowed domains
- [ ] Widget requests from unlisted domains are rejected
- [ ] An empty allowlist disables the widget entirely

**Expected Result:** Widget is protected from unauthorized embedding.

---

### US-7.3: Start a Conversation via the Widget
**As a** Customer  
**I want to** start a support conversation through the chat widget  
**So that** I can get help without leaving the page

**Acceptance Criteria:**
- [ ] Widget shows a floating button that opens a chat panel
- [ ] Customer can optionally provide name and email before starting
- [ ] Customer submits a message to begin the conversation
- [ ] A ticket is automatically created in SheepDesk

**Expected Result:** Customer conversation is initiated and a ticket is created instantly.

---

### US-7.4: Receive Replies in the Widget
**As a** Customer  
**I want to** see agent and AI replies appear in the widget in real time  
**So that** I can have a live conversation without refreshing the page

**Acceptance Criteria:**
- [ ] Agent replies appear in the widget instantly
- [ ] AI streaming responses display token by token
- [ ] A typing indicator is shown while a response is being generated

**Expected Result:** Customer sees every response as soon as it is sent or streamed.

---

### US-7.5: Request a Human Agent in the Widget
**As a** Customer  
**I want to** request to speak with a human agent when AI is handling my conversation  
**So that** I can escalate to a real person when needed

**Acceptance Criteria:**
- [ ] Widget shows a "Talk to a human" option when AI auto-reply is active
- [ ] Requesting a human sets a flag on the ticket and notifies available agents
- [ ] AI stops auto-replying after the customer requests a human
- [ ] Customer sees a confirmation message that an agent will assist soon
- [ ] This feature can be disabled per company in widget settings

**Expected Result:** Customer can escalate to human support at any point during an AI conversation.

---

### US-7.6: Configure Widget Appearance and Behavior
**As an** Owner or Admin  
**I want to** configure the widget's appearance and messaging  
**So that** it matches our brand and communication style

**Acceptance Criteria:**
- [ ] Configurable: primary color, bot name, avatar, welcome message, placeholder text, out-of-office message
- [ ] Owner can enable or disable AI replies in the widget
- [ ] Out-of-office message is shown outside defined business hours
- [ ] Changes are saved and reflected in the widget immediately

**Expected Result:** Widget looks and behaves according to company preferences.

---

## 8. AI Features

### US-8.1: Generate a Suggested Reply
**As an** Agent  
**I want to** request an AI-generated reply suggestion for the current ticket  
**So that** I can respond faster and more consistently

**Acceptance Criteria:**
- [ ] Agent clicks "Generate suggestion" in the ticket reply area
- [ ] AI retrieves ticket context and relevant knowledge using the Laravel AI SDK
- [ ] Suggested reply appears in a draft state for review
- [ ] Agent can accept, edit, regenerate, or discard the suggestion
- [ ] Each suggestion is logged and counts against the company's AI usage

**Expected Result:** Agent has a quality draft reply ready to review without starting from scratch.

---

### US-8.2: AI Auto-Reply to Customer
**As the** system (when Auto-Reply or Hybrid mode is enabled)  
**I want to** automatically send an AI-generated reply when conditions are met  
**So that** customers receive instant responses even when no agent is available

**Acceptance Criteria:**
- [ ] Auto-reply only sent when: company mode allows it, ticket is not critical, customer has not requested a human, RAG confidence meets the threshold, and usage limits are not exceeded
- [ ] AI does not auto-reply to: legal threats, churn-risk cancellation requests, billing disputes, angry customers, or messages with insufficient knowledge context
- [ ] Reply is sent as message type `ai` with real-time streaming via the Laravel AI SDK
- [ ] Auto-reply is visible in the conversation history for the agent to review

**Expected Result:** Customers receive instant, context-aware responses when safe and appropriate.

---

### US-8.3: Generate Ticket Summary
**As an** Agent or Supervisor  
**I want to** generate an AI summary of a ticket conversation  
**So that** I can quickly understand the state of the ticket without reading every message

**Acceptance Criteria:**
- [ ] Agent can click "Generate summary" in the ticket detail view
- [ ] Summary includes: Problem, Context, Actions Taken, Current Status, Sentiment, Recommended Next Step
- [ ] Summary is stored and displayed in the ticket sidebar
- [ ] Summary can be manually regenerated at any time
- [ ] Summary is auto-generated before ticket close and on ticket transfer

**Expected Result:** Agent gets a structured overview of any ticket in seconds.

---

### US-8.4: View AI Sentiment Analysis
**As an** Agent or Supervisor  
**I want to** see the AI-detected sentiment of a ticket  
**So that** I can quickly gauge the customer's emotional state and prioritize accordingly

**Acceptance Criteria:**
- [ ] Sentiment is one of: `positive`, `neutral`, `negative`, `angry`, `urgent`, `churn_risk`
- [ ] Sentiment badge displayed on the ticket in the inbox and in the ticket detail view
- [ ] Sentiment updates automatically when new customer messages arrive
- [ ] Confidence score and reasoning are visible in the ticket sidebar

**Expected Result:** Agent can read the customer's emotional state at a glance.

---

### US-8.5: View AI Priority Analysis
**As an** Agent or Supervisor  
**I want to** see the AI-suggested ticket priority with an explanation  
**So that** I can understand and trust the priority score before acting on it

**Acceptance Criteria:**
- [ ] Priority score and resulting priority level displayed in the ticket sidebar
- [ ] Score breakdown visible (e.g., "+30 angry sentiment", "+35 churn risk")
- [ ] Priority determined by hybrid rules + AI classification via the Laravel AI SDK
- [ ] Agent can manually override the AI-assigned priority

**Expected Result:** Agent understands why a ticket is high or critical priority without guessing.

---

### US-8.6: View Similar Resolved Tickets
**As an** Agent  
**I want to** see previously resolved tickets similar to the current one  
**So that** I can quickly find proven solutions and apply them

**Acceptance Criteria:**
- [ ] Similar tickets panel visible in the ticket sidebar
- [ ] Each result shows: ticket number, subject, similarity percentage, and resolution summary
- [ ] Results ranked by vector similarity using pgvector, filtered by `company_id`
- [ ] Clicking a result opens the resolved ticket in a read-only preview

**Expected Result:** Agent can resolve recurring issues faster by reusing past solutions.

---

## 9. Knowledge Base & Documents

### US-9.1: Create and Publish a Knowledge Article
**As an** Admin  
**I want to** create and publish knowledge articles  
**So that** the AI can use them to answer customer questions accurately

**Acceptance Criteria:**
- [ ] Admin can create an article with title, category, and markdown content
- [ ] Article can be saved as draft or published
- [ ] Publishing triggers background embedding generation
- [ ] Published articles are available to the RAG system

**Expected Result:** Article content is indexed and available to the AI for future queries.

---

### US-9.2: Edit and Republish a Knowledge Article
**As an** Admin  
**I want to** edit and republish a knowledge article  
**So that** the AI always uses up-to-date information

**Acceptance Criteria:**
- [ ] Admin can edit title, category, and content of any article
- [ ] Saving changes to a published article triggers re-embedding via a background job
- [ ] Article status can be changed between draft, published, and archived
- [ ] Archived articles are excluded from RAG retrieval

**Expected Result:** Knowledge base stays current and AI answers reflect the latest content.

---

### US-9.3: Upload a Document
**As an** Admin  
**I want to** upload documents (PDF, DOCX, TXT, MD) to the knowledge base  
**So that** the AI can extract and use their content to answer customer questions

**Acceptance Criteria:**
- [ ] Supported formats: PDF, DOCX, TXT, MD
- [ ] File size limit enforced based on company plan
- [ ] Upload triggers a background processing job (extract → chunk → embed)
- [ ] Admin can see processing status: `pending`, `processing`, `processed`, `processing_failed`
- [ ] On failure, a clear message explains how to resolve it

**Expected Result:** Document content is extracted, chunked, and indexed for RAG use.

---

### US-9.4: AI Answers Using Company Knowledge (RAG)
**As the** system  
**I want to** retrieve relevant knowledge chunks and use them to generate contextual AI answers  
**So that** AI responses are grounded in verified company information

**Acceptance Criteria:**
- [ ] Customer message triggers an embedding query against `knowledge_chunks` via pgvector
- [ ] Results are filtered by `company_id` and source visibility
- [ ] Retrieved chunks are passed as context to the AI via the Laravel AI SDK
- [ ] If no relevant context is found, AI escalates to human instead of inventing an answer
- [ ] Sources used are logged and visible to the agent in the ticket sidebar

**Expected Result:** AI only answers based on the company's own knowledge and never invents facts.

---

## 10. Plans & Usage

### US-10.1: View Current Plan and Usage
**As an** Owner or Admin  
**I want to** view my current plan and consumption metrics  
**So that** I can monitor usage and act before limits are reached

**Acceptance Criteria:**
- [ ] Plan & Usage page shows: plan name, usage per metric (tickets, agents, AI requests, tokens, document storage)
- [ ] Each metric shows used vs. limit with a visual progress indicator
- [ ] Monthly reset date displayed
- [ ] Usage refreshes in near real time

**Expected Result:** Owner has clear visibility into where the company stands against its plan limits.

---

### US-10.2: Plan Limit Enforcement
**As the** system  
**I want to** enforce plan limits on key actions  
**So that** companies cannot exceed their quota without upgrading

**Acceptance Criteria:**
- [ ] Actions blocked when limit is reached: AI suggestions, auto-replies, document uploads, ticket creation (if at limit)
- [ ] Support ticket flow continues to work without AI even when AI limits are hit
- [ ] Agents see clear, actionable error messages when an action is blocked
- [ ] Admins and Owners see an upgrade prompt when any limit is reached

**Expected Result:** Usage stays within plan boundaries and users understand why an action was blocked.

---

## Appendix: User Story Status

| ID | Story | Priority | Status |
|---|---|---|---|
| US-1.1 | Company Registration | High | Pending |
| US-1.2 | Login | High | Pending |
| US-1.3 | Logout | High | Pending |
| US-1.4 | Password Reset | High | Pending |
| US-1.5 | Company Profile Configuration | High | Pending |
| US-1.6 | AI Behavior Mode Selection | High | Pending |
| US-2.1 | Invite a Team Member | High | Pending |
| US-2.2 | Edit or Remove a Team Member | Medium | Pending |
| US-2.3 | Create and Manage Teams | Medium | Pending |
| US-3.1 | Automatic Customer Record Creation | High | Pending |
| US-3.2 | View Customer Profile and Ticket History | Medium | Pending |
| US-4.1 | Automatic Ticket Creation from Widget | High | Pending |
| US-4.2 | Manual Ticket Creation | Medium | Pending |
| US-4.3 | View and Filter the Ticket Inbox | High | Pending |
| US-4.4 | Assign a Ticket to an Agent or Team | High | Pending |
| US-4.5 | Change Ticket Status | High | Pending |
| US-4.6 | Close and Reopen a Ticket | High | Pending |
| US-5.1 | Send a Reply to a Customer | High | Pending |
| US-5.2 | Add an Internal Note | Medium | Pending |
| US-5.3 | View Full Message History | High | Pending |
| US-5.4 | See Typing Indicators | Low | Pending |
| US-6.1 | Real-Time Inbox Updates | High | Pending |
| US-6.2 | Real-Time Conversation Updates | High | Pending |
| US-7.1 | Embed the Widget on a Website | High | Pending |
| US-7.2 | Configure Allowed Widget Domains | High | Pending |
| US-7.3 | Start a Conversation via the Widget | High | Pending |
| US-7.4 | Receive Replies in the Widget | High | Pending |
| US-7.5 | Request a Human Agent in the Widget | Medium | Pending |
| US-7.6 | Configure Widget Appearance and Behavior | Medium | Pending |
| US-8.1 | Generate a Suggested Reply | High | Pending |
| US-8.2 | AI Auto-Reply to Customer | High | Pending |
| US-8.3 | Generate Ticket Summary | High | Pending |
| US-8.4 | View AI Sentiment Analysis | High | Pending |
| US-8.5 | View AI Priority Analysis | High | Pending |
| US-8.6 | View Similar Resolved Tickets | Medium | Pending |
| US-9.1 | Create and Publish a Knowledge Article | High | Pending |
| US-9.2 | Edit and Republish a Knowledge Article | Medium | Pending |
| US-9.3 | Upload a Document | High | Pending |
| US-9.4 | AI Answers Using Company Knowledge (RAG) | High | Pending |
| US-10.1 | View Current Plan and Usage | Medium | Pending |
| US-10.2 | Plan Limit Enforcement | Medium | Pending |
