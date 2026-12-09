-- Chairside v1.0 / Pass 4 verified global oncology & supportive-care source registry and sample published stories.
-- Every endpoint below is a verified official or peer-reviewed public feed/API.
-- Edge Functions and the Science Editor pipeline own live ingestion and vetting.

-- Retire deprecated legacy sources, HTTP 404 feeds, and superseded v1.0 PubMed queries (delete when unreferenced, otherwise deactivate).
-- Note: https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi is now owned by the active
-- NCBI PMC Open-Access Oncology & Supportive Care source (db=pmc) below.
delete from public.sources s
where s.feed_url in (
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi',
  'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/drugs/rss.xml',
  'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/disco/rss.xml',
  'https://feeds.npr.org/103537970/rss.xml',
  'https://feeds.npr.org/1128/rss.xml',
  'https://www.statnews.com/category/biotech/feed/',
  'https://www.statnews.com/category/pharma/feed/',
  'https://www.statnews.com/category/in-the-lab/feed/',
  'https://www.nature.com/natcancer.rss',
  'https://www.nature.com/nm.rss',
  'https://www.nature.com/subjects/cancer.rss',
  'https://www.cancer.gov/syndication/rss',
  'https://www.cancer.gov/PublishedContent/RSS/syndication/rss/blog-series.rss',
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%29%20AND%20%22Neoplasms%22%5BMeSH%5D%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%28%22Mice%22%5BMeSH%5D%20OR%20%22Rats%22%5BMeSH%5D%20OR%20%22Cell%20Line%2C%20Tumor%22%5BMeSH%5D%29',
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%29%20AND%20%22Neoplasms%22%5BMeSH%5D%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%28%22Mice%22%5BMeSH%5D%20OR%20%22Rats%22%5BMeSH%5D%20OR%20%22Cell%20Line%2C%20Tumor%22%5BMeSH%5D%29',
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%22Neoplasms%22%5BMeSH%5D%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D'
)
and not exists (
  select 1
  from public.raw_candidates rc
  where rc.source_id = s.id
);

update public.sources
set active = false
where feed_url in (
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi',
  'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/drugs/rss.xml',
  'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/disco/rss.xml',
  'https://feeds.npr.org/103537970/rss.xml',
  'https://feeds.npr.org/1128/rss.xml',
  'https://www.statnews.com/category/biotech/feed/',
  'https://www.statnews.com/category/pharma/feed/',
  'https://www.statnews.com/category/in-the-lab/feed/',
  'https://www.nature.com/natcancer.rss',
  'https://www.nature.com/nm.rss',
  'https://www.nature.com/subjects/cancer.rss',
  'https://www.cancer.gov/syndication/rss',
  'https://www.cancer.gov/PublishedContent/RSS/syndication/rss/blog-series.rss',
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%29%20AND%20%22Neoplasms%22%5BMeSH%5D%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%28%22Mice%22%5BMeSH%5D%20OR%20%22Rats%22%5BMeSH%5D%20OR%20%22Cell%20Line%2C%20Tumor%22%5BMeSH%5D%29',
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%29%20AND%20%22Neoplasms%22%5BMeSH%5D%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%28%22Mice%22%5BMeSH%5D%20OR%20%22Rats%22%5BMeSH%5D%20OR%20%22Cell%20Line%2C%20Tumor%22%5BMeSH%5D%29',
  'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%22Neoplasms%22%5BMeSH%5D%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D'
);

-- Migrate any pre-Pass-4 URLs in place before upserting so re-seeding stays duplicate-free.
update public.sources
set feed_url = 'https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100'
where feed_url = 'https://api.fda.gov/drug/shortages.json'
  and not exists (
    select 1 from public.sources s2
    where s2.feed_url = 'https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100'
  );

update public.sources
set feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(SRC%3AMED)%20AND%20(OPEN_ACCESS%3AY)%20AND%20(LICENSE%3A%22cc%20by%22%20OR%20LICENSE%3A%22cc0%22)%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative))'
where (
    feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search'
    or feed_url like 'https://www.ebi.ac.uk/europepmc/webservices/rest/search?%'
  )
  and not exists (
    select 1 from public.sources s2
    where s2.feed_url = 'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(SRC%3AMED)%20AND%20(OPEN_ACCESS%3AY)%20AND%20(LICENSE%3A%22cc%20by%22%20OR%20LICENSE%3A%22cc0%22)%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative))'
  );

update public.sources
set feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D'
where feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D'
  and not exists (
    select 1 from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D'
  );

update public.sources
set feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
where feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
  and not exists (
    select 1 from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
  );

update public.sources
set feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
where feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
  and not exists (
    select 1 from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D'
  );

update public.sources
set feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
where feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=10&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
  and not exists (
    select 1 from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
  );

update public.sources
set feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
where feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=10&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
  and not exists (
    select 1 from public.sources s2
    where s2.feed_url = 'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29'
  );

-- Structured Pass 4 multi-jurisdiction oncology & supportive-care source registry.
-- Note: All 5 PubMed lanes enforce reldate=45 and datetype=edat; Europe PMC uses
-- a fast ~1.4s synonym=FALSE CC-BY/CC0 title-scoped query; NCBI PMC OA (db=pmc)
-- filters CC-BY/CC0 at search time; EMA EPAR, UK MHRA Search API + Drug Safety
-- Update JSON API, Health Canada Alerts & Recalls, NCI CRCHD, and NCI CGH are
-- active; HTTP 404 blog-series.rss, NICE HTML (WAF 403), and Health Canada
-- unpaginated NOC dump (23.34 MB) remain retired/deactivated.
insert into public.sources (
  name,
  feed_url,
  source_kind,
  jurisdiction,
  requires_primary_doi,
  is_general_feed,
  config,
  active
) values
  (
    'PubMed Tier 1A Completed Cochrane Oncology & Supportive Care Reviews',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1A", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1B Clinical Oncology Journals',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1B", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1C Supportive Care Journals',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1C", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1B-Epub Clinical Oncology Ahead-of-Print',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1B-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat"}'::jsonb,
    true
  ),
  (
    'PubMed Tier 1C-Epub Supportive Care Ahead-of-Print',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"tier": "1C-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}'::jsonb,
    true
  ),
  (
    'NCBI PMC Open-Access Oncology & Supportive Care',
    'https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi',
    'pubmed_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"adapter": "pmc_oa_query", "db": "pmc", "reldate": 45, "reldate_days": 45, "datetype": "edat", "retmax": 15, "open_access_only": true, "license_filter": "(\"cc by license\"[Filter] OR \"cc0 license\"[Filter])", "journals": ["Lancet Oncol", "J Clin Oncol", "JAMA Oncol", "Ann Oncol", "Nat Med", "NEJM Evid", "ESMO Open", "JCO Oncol Pract", "J Immunother Cancer", "Blood Adv", "Support Care Cancer", "J Pain Symptom Manage"]}'::jsonb,
    true
  ),
  (
    'Europe PMC Open Access Oncology API',
    'https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(SRC%3AMED)%20AND%20(OPEN_ACCESS%3AY)%20AND%20(LICENSE%3A%22cc%20by%22%20OR%20LICENSE%3A%22cc0%22)%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative))',
    'europe_pmc_query',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"open_access_only": true, "synonym": false, "query_filter": "OPEN_ACCESS:Y", "query": "(SRC:MED) AND (OPEN_ACCESS:Y) AND (LICENSE:\"cc by\" OR LICENSE:\"cc0\") AND (PUB_TYPE:\"Randomized Controlled Trial\" OR PUB_TYPE:\"Clinical Trial, Phase III\" OR PUB_TYPE:\"Clinical Trial, Phase II\" OR PUB_TYPE:\"Clinical Trial\" OR PUB_TYPE:\"Practice Guideline\" OR PUB_TYPE:\"Guideline\") AND (TITLE:(cancer OR carcinoma OR oncology OR tumor OR tumour OR leukemia OR leukaemia OR lymphoma OR myeloma OR melanoma OR sarcoma OR glioma OR chemotherapy OR immunotherapy OR \"supportive care\" OR palliative))", "pubmed_fallback": true, "result_type": "core", "page_size": 25}'::jsonb,
    true
  ),
  (
    'FDA Oncology / Hematologic Approval Notifications',
    'https://www.fda.gov/drugs/cancer-approvals/oncology-cancerhematologic-malignancies-approval-notifications',
    'html',
    'US_FDA',
    false,
    false,
    '{"page_type": "fda_oncology_approvals"}'::jsonb,
    true
  ),
  (
    'FDA Verified Clinical Benefit Cancer Approvals',
    'https://www.fda.gov/drugs/cancer-approvals/verified-clinical-benefit-cancer-accelerated-approvals',
    'reference',
    'US_FDA',
    false,
    false,
    '{"consumer": "reference_ledger", "approval_pathway": "regular", "purpose": "historical_conversion_ledger"}'::jsonb,
    true
  ),
  (
    'FDA Withdrawn Cancer Accelerated Approvals',
    'https://www.fda.gov/drugs/cancer-approvals/withdrawn-cancer-accelerated-approvals',
    'reference',
    'US_FDA',
    false,
    false,
    '{"consumer": "check-retractions", "approval_pathway": "accelerated", "purpose": "retraction_and_withdrawal_check"}'::jsonb,
    true
  ),
  (
    'FDA Biologics RSS',
    'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/biologics/rss.xml',
    'rss',
    'US_FDA',
    false,
    true,
    '{}'::jsonb,
    true
  ),
  (
    'FDA Press Releases RSS',
    'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/press-releases/rss.xml',
    'rss',
    'US_FDA',
    false,
    true,
    '{}'::jsonb,
    true
  ),
  (
    'FDA MedWatch Safety Alerts RSS',
    'https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/medwatch/rss.xml',
    'rss',
    'US_FDA',
    false,
    true,
    '{"safety_alerts": true}'::jsonb,
    true
  ),
  (
    'openFDA Drug Approvals API',
    'https://api.fda.gov/drug/drugsfda.json',
    'api',
    'US_FDA',
    false,
    true,
    '{"application_prefixes": ["NDA", "BLA"], "submission_types": ["ORIG", "SUPPL"], "submission_status": "AP", "submission_class_codes": ["EFFICACY", "NEW_INDICATION", "TYPE 1", "TYPE 1/4", "TYPE 3", "TYPE 4", "TYPE 5", "TYPE 6"], "exclude_submission_class_codes": ["LABELING", "MANUFACTURING (CMC)", "REMS"], "enrichment_endpoint": "https://api.fda.gov/drug/label.json"}'::jsonb,
    true
  ),
  (
    'openFDA Drug Label Enrichment API',
    'https://api.fda.gov/drug/label.json',
    'reference',
    'US_FDA',
    false,
    false,
    '{"consumer": "enrichment", "purpose": "fda_label_indications_and_boxed_warnings"}'::jsonb,
    true
  ),
  (
    'openFDA Drug Shortages API',
    'https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100',
    'api',
    'US_FDA',
    false,
    false,
    '{"is_supportive_care": true, "topic": "drug_shortages", "sort": "update_date:desc", "limit": 100}'::jsonb,
    true
  ),
  (
    'European Medicines Agency (EMA) New Human Medicines & News RSS',
    'https://www.ema.europa.eu/en/news.xml',
    'rss',
    'EU_EMA',
    false,
    true,
    '{"regulator": "EMA"}'::jsonb,
    true
  ),
  (
    'EMA New Human Medicines (EPAR)',
    'https://www.ema.europa.eu/en/human-medicine-new.xml',
    'rss',
    'EU_EMA',
    false,
    true,
    '{"regulator": "EMA", "feed_type": "epar_new_human_medicines"}'::jsonb,
    true
  ),
  (
    'Health Canada Notice of Compliance (NOC) API',
    'https://health-products.canada.ca/api/notice-of-compliance/noticeofcompliancemain/?lang=en&type=json',
    'api',
    'HEALTH_CANADA',
    false,
    false,
    '{"regulator": "Health Canada", "deactivated_reason": "unpaginated_23mb_dump"}'::jsonb,
    false
  ),
  (
    'Health Canada Health Product Alerts & Recalls',
    'https://recalls-rappels.canada.ca/en/feed/health-products-alerts-recalls',
    'rss',
    'HEALTH_CANADA',
    false,
    true,
    '{"regulator": "Health Canada", "safety_alerts": true}'::jsonb,
    true
  ),
  (
    'UK MHRA Drug Safety Update Atom Feed',
    'https://www.gov.uk/drug-safety-update.atom',
    'atom',
    'UK_MHRA',
    false,
    true,
    '{"regulator": "MHRA", "safety_alerts": true}'::jsonb,
    true
  ),
  (
    'UK MHRA Oncology & Safety Search API',
    'https://www.gov.uk/api/search.json?q=cancer+OR+oncology+OR+tumour+OR+leukaemia+OR+lymphoma+OR+myeloma+OR+carcinoma&filter_organisations=medicines-and-healthcare-products-regulatory-agency&order=-public_timestamp&count=15&fields=title,link,description,public_timestamp',
    'api',
    'UK_MHRA',
    false,
    false,
    '{"adapter": "gov_uk_search_api", "regulator": "MHRA", "safety_alerts": true}'::jsonb,
    true
  ),
  (
    'UK MHRA Drug Safety Update JSON API',
    'https://www.gov.uk/api/search.json?filter_format=drug_safety_update&order=-public_timestamp&count=15&fields=title,link,description,public_timestamp',
    'gov_uk_search_api',
    'UK_MHRA',
    false,
    true,
    '{"adapter": "gov_uk_search_api", "regulator": "MHRA", "safety_alerts": true}'::jsonb,
    true
  ),
  (
    'NICE Oncology Technology Appraisals',
    'https://www.nice.org.uk/guidance/published?ngt=Technology%20appraisal%20guidance',
    'html',
    'UK_MHRA',
    false,
    true,
    '{"regulator": "NICE", "guidance_type": "Technology appraisal guidance", "deactivated_reason": "waf_403_blocked"}'::jsonb,
    false
  ),
  (
    'ClinicalTrials.gov Completed Phase 3 API',
    'https://clinicaltrials.gov/api/v2/studies',
    'api',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"active_ingestion": true, "nct_verification": true, "query_params": {"query.cond": "cancer", "filter.advanced": "AREA[Phase]PHASE3 AND AREA[HasResults]true", "sort": "ResultsFirstPostDate:desc", "pageSize": 25}}'::jsonb,
    true
  ),
  (
    'NCI Cancer Currents RSS',
    'https://www.cancer.gov/publishedcontent/rss/news-events/cancer-currents-blog.rss',
    'rss',
    'GLOBAL_TRIAL',
    false,
    false,
    '{}'::jsonb,
    true
  ),
  (
    'NCI News Releases RSS',
    'https://www.cancer.gov/publishedcontent/rss/syndication/rss/ncinewsreleases.rss',
    'rss',
    'GLOBAL_TRIAL',
    false,
    false,
    '{}'::jsonb,
    true
  ),
  (
    'NCI Cancer Health Disparities & Survivorship Blog RSS',
    'https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/crchd/blog.rss',
    'rss',
    'US_FDA',
    false,
    false,
    '{"publisher": "NCI", "is_supportive_care": true}'::jsonb,
    true
  ),
  (
    'NCI Center for Global Health Oncology Blog RSS',
    'https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/cgh/blog.rss',
    'rss',
    'GLOBAL_TRIAL',
    false,
    false,
    '{"publisher": "NCI"}'::jsonb,
    true
  ),
  (
    'ESMO Oncology News RSS',
    'https://www.esmo.org/rss/feed/esmo-news',
    'rss',
    'EU_EMA',
    true,
    false,
    '{"discovery_signal_only": true, "requires_primary_doi": true}'::jsonb,
    true
  ),
  (
    'MASCC Supportive Care RSS',
    'https://mascc.org/feed/',
    'rss',
    'GLOBAL_TRIAL',
    true,
    false,
    '{"discovery_signal_only": true, "requires_primary_doi": true, "is_supportive_care": true}'::jsonb,
    true
  )
on conflict (feed_url) do update set
  name = excluded.name,
  source_kind = excluded.source_kind,
  jurisdiction = excluded.jurisdiction,
  requires_primary_doi = excluded.requires_primary_doi,
  is_general_feed = excluded.is_general_feed,
  config = excluded.config,
  active = excluded.active;

-- Remove superseded pre-v1.0 sample rows lacking deterministic IDs so re-seeding stays clean.
delete from public.stories
where raw_candidate_id is null
  and primary_source_url in (
    'https://www.fda.gov/drugs/resources-information-approved-drugs/fda-approves-datopotamab-deruxtecan-dlnk-unresectable-or-metastatic-hr-positive-her2-negative-breast',
    'https://www.fda.gov/drugs/resources-information-approved-drugs/fda-approves-amivantamab-vmjw-lazertinib-advanced-non-small-cell-lung-cancer',
    'https://www.fda.gov/drugs/resources-information-approved-drugs/fda-approves-durvalumab-resectable-gastric-and-gastroesophageal-junction-adenocarcinoma',
    'https://www.fda.gov/drugs/resources-information-approved-drugs/fda-approves-axatilimab-csfr-chronic-graft-versus-host-disease',
    'https://www.fda.gov/drugs/resources-information-approved-drugs/fda-approves-darolutamide-metastatic-castration-sensitive-prostate-cancer',
    'https://pubmed.ncbi.nlm.nih.gov/31873990/'
  );

-- Seed the 6 clinically verified sample stories matching app/assets/mock/sample_edition.json.
insert into public.stories (
  id,
  badge,
  cancer_tag,
  headline,
  why_it_matters,
  layer_two_body,
  study_context,
  primary_source_label,
  primary_source_url,
  evidence_stage,
  status,
  nod_count,
  published_at,
  source_name,
  edition_date,
  source_published_at,
  jurisdiction,
  approval_pathway,
  is_supportive_care,
  retraction_status
) values
  (
    'c1a50001-0001-4001-8001-000000000001',
    'FDA Approval · Breast Cancer',
    'Breast',
    'FDA approves datopotamab deruxtecan for hormone receptor positive breast cancer',
    'Datopotamab deruxtecan gives adults whose hormone receptor positive, HER2-negative breast cancer grew after hormone therapy and chemotherapy another treatment option. In the study, it slowed cancer growth for a median of 6.9 months compared with 4.9 months on standard chemotherapy, though final overall survival did not differ significantly between groups (18.6 vs 18.3 months; HR 1.01).',
    'Datopotamab deruxtecan links an antibody to a chemotherapy medicine so the drug delivers treatment directly to cells carrying TROP2, a protein found on the surface of many breast cancer cells. HER2 (human epidermal growth factor receptor 2) is another cell-surface growth protein; HER2-negative means the tumor does not make high levels of HER2, so standard HER2-directed drugs do not apply. Common side effects included mouth sores (stomatitis), nausea, fatigue, hair loss, constipation, and eye surface effects such as dry eye and keratitis (corneal inflammation), along with lab blood count and liver enzyme changes.',
    'Study context and limits: Phase III TROPION-Breast01 trial, 732 patients randomized 1:1 (365 to datopotamab deruxtecan vs 367 to investigator''s choice of chemotherapy). Median progression-free survival was 6.9 vs 4.9 months (HR 0.63; p < 0.0001), confirmed response rate was 36% vs 23%, and final median overall survival was 18.6 vs 18.3 months (HR 1.01; 95% CI 0.83 to 1.22, not statistically significant). Clinicians also monitor for lung inflammation (interstitial lung disease) and corneal eye symptoms.',
    'Read the FDA approval summary',
    'https://www.fda.gov/drugs/cancer-approvals/fda-approves-datopotamab-deruxtecan-dlnk-unresectable-or-metastatic-hr-positive-her2-negative-breast',
    'fda_approval',
    'published',
    0,
    '2026-12-06T12:00:00Z',
    'U.S. FDA',
    '2026-12-06',
    '2025-01-17T00:00:00Z',
    'US_FDA',
    'regular',
    false,
    'clear'
  ),
  (
    'c1a50002-0002-4002-8002-000000000002',
    'FDA Approval · Lung Cancer',
    'Lung',
    'FDA approves amivantamab with lazertinib as a first treatment for EGFR-mutated lung cancer',
    'Amivantamab combined with lazertinib provides a chemotherapy-free first-line option for adults with locally advanced or metastatic non-small cell lung cancer driven by EGFR exon 19 deletion or exon 21 L858R mutations. Among the 858 patients in the two compared approved arms (429 vs 429), median time without cancer growth was 23.7 months compared with 16.6 months on osimertinib alone.',
    'EGFR (epidermal growth factor receptor) and MET (mesenchymal-epithelial transition factor) are two proteins on lung cancer cells that signal the cells to keep dividing. Lazertinib is a daily tablet that blocks EGFR inside the cell, while amivantamab is an infused antibody that blocks both EGFR and MET from the outside to address common resistance paths. Rash, nail changes (nail toxicity), infusion reactions, swelling, mouth sores, and fatigue were common, and because blood clots (venous thromboembolism) occurred more often with the pair, preventive blood-clot medicine (prophylactic anticoagulation) is recommended for the first 4 months.',
    'Study context and limits: Phase III MARIPOSA trial enrolled 1,074 patients across 3 arms (2:2:1), with primary progression-free survival compared across 858 patients (429 receiving amivantamab plus lazertinib vs 429 receiving osimertinib alone; 216 received unapproved lazertinib monotherapy). Median progression-free survival was 23.7 vs 16.6 months (HR 0.70; p = 0.0002). Overall survival results were immature at approval (55% of prespecified deaths reported, with no detriment observed), and the combination carries higher side-effect rates requiring active monitoring.',
    'Read the FDA approval summary',
    'https://www.fda.gov/drugs/cancer-approvals/fda-approves-lazertinib-amivantamab-vmjw-non-small-lung-cancer',
    'fda_approval',
    'published',
    0,
    '2026-12-06T11:00:00Z',
    'U.S. FDA',
    '2026-12-06',
    '2024-08-19T00:00:00Z',
    'US_FDA',
    'regular',
    false,
    'clear'
  ),
  (
    'c1a50003-0003-4003-8003-000000000003',
    'FDA Approval · GI Cancer',
    'Colorectal & GI',
    'FDA approves durvalumab with FLOT chemotherapy around surgery for stomach cancer',
    'Adding durvalumab to standard FLOT chemotherapy before and after surgery lowered the risk of cancer returning or progressing in adults with operable Stage II to IVA stomach or gastroesophageal junction cancer. In the study of 948 patients, median event-free survival had not been reached with durvalumab plus FLOT, compared with 32.8 months on FLOT alone (HR 0.71).',
    'Durvalumab is an immunotherapy infusion that helps immune cells recognize cancer cells, and FLOT is a four-drug chemotherapy regimen (fluorouracil, leucovorin, oxaliplatin, and docetaxel) given before and after surgery, followed by durvalumab alone. Event-free survival measures the time patients live without the cancer growing before surgery, coming back after surgery, or causing death; complete pathologic response (no invasive cancer left in tissue removed at surgery) occurred in 19.2% vs 7.2% of patients. Warnings include immune-mediated side effects in healthy organs and infusion reactions.',
    'Study context and limits: Phase III MATTERHORN trial, 948 patients randomized 1:1 to durvalumab plus FLOT or placebo plus FLOT. Median event-free survival was not reached vs 32.8 months (HR 0.71; p < 0.001), pathological complete response was 19.2% vs 7.2% (p < 0.001), and median overall survival was not reached in either arm (HR 0.78; 95% CI 0.63 to 0.96; p = 0.021). The trial applies to surgically removable Stage II to IVA disease and was not designed to separate the effect before surgery from the effect after surgery.',
    'Read the FDA approval summary',
    'https://www.fda.gov/drugs/cancer-approvals/fda-approves-durvalumab-resectable-gastric-or-gastroesophageal-junction-adenocarcinoma',
    'fda_approval',
    'published',
    0,
    '2026-12-06T10:00:00Z',
    'U.S. FDA',
    '2026-12-06',
    '2025-11-25T00:00:00Z',
    'US_FDA',
    'regular',
    false,
    'clear'
  ),
  (
    'c1a50004-0004-4004-8004-000000000004',
    'FDA Approval · Blood & Marrow',
    'Blood & Marrow',
    'FDA approves axatilimab for chronic graft-versus-host disease after two prior therapies',
    'Axatilimab-csfr gives adults and children weighing at least 40 kg another option when chronic graft-versus-host disease persists after two prior systemic treatments. In the AGAVE-201 study, 75% of the 79 patients treated at the approved 0.3 mg/kg intravenous dose every 2 weeks experienced a measurable symptom response.',
    'After a donor stem cell transplant, donor immune cells can cause chronic inflammation and tissue scarring in the skin, mouth, eyes, liver, or lungs. Axatilimab blocks CSF-1R (colony stimulating factor-1 receptor) on inflammatory cells that drive that tissue damage, and is given as a 30-minute intravenous infusion at 0.3 mg/kg (up to 35 mg) every 2 weeks. Common side effects and lab findings included liver and pancreatic enzyme elevations (AST, ALT, amylase, lipase), infections, low phosphate or hemoglobin, fatigue, nausea, headache, and cough.',
    'Study context and limits: Open-label AGAVE-201 dose-ranging trial evaluated 3 doses across 241 total patients (published Phase II cohort), including 79 patients at the recommended 0.3 mg/kg every-2-weeks dose where overall response rate through Cycle 7 Day 1 was 75% (95% CI 64% to 84%) and median time to first response was 1.5 months; 60% of responders remained free of death or new systemic therapy for at least 12 months. Because all cohorts received axatilimab without a comparison drug, the study measures response rather than superiority over other options.',
    'Read the FDA approval summary',
    'https://www.fda.gov/drugs/cancer-approvals/fda-approves-axatilimab-csfr-chronic-graft-versus-host-disease',
    'fda_approval',
    'published',
    0,
    '2026-12-06T09:00:00Z',
    'U.S. FDA',
    '2026-12-06',
    '2024-08-14T00:00:00Z',
    'US_FDA',
    'regular',
    false,
    'clear'
  ),
  (
    'c1a50005-0005-4005-8005-000000000005',
    'FDA Approval · Prostate Cancer',
    'Prostate',
    'FDA approves darolutamide with hormone therapy for metastatic prostate cancer',
    'Adding oral darolutamide to standard androgen deprivation therapy gives people with metastatic castration-sensitive prostate cancer a chemotherapy-free option that delays scan-confirmed cancer growth. In the ARANOTE study of 669 patients, the relative risk of radiographic progression or death fell by 46% (HR 0.54), with median time without scan-detected growth not yet reached vs 25 months on hormone therapy alone, though final overall survival showed no statistically significant improvement (HR 0.78; 95% CI 0.58 to 1.05).',
    'Darolutamide blocks the androgen receptor that prostate cancer cells rely on to grow, and it is taken as tablets twice daily alongside standard hormone suppression. In absolute terms, more than half of patients taking darolutamide remained free of scan-confirmed progression at the study cutoff, compared with a median of 25 months (95% CI 19 months to not reached) on hormone therapy plus placebo. Adverse reactions matched prior single-agent darolutamide experience, and prescribing information carries warnings and precautions for ischemic heart disease, seizure, and embryo-fetal toxicity.',
    'Study context and limits: Phase III randomized, double-blind ARANOTE trial, 669 patients receiving darolutamide or placebo alongside androgen deprivation therapy. Radiographic progression-free survival improved significantly (HR 0.54; 95% CI 0.41 to 0.71; p < 0.0001; median not reached vs 25 months), whereas the final overall survival analysis did not show a statistically significant difference (HR 0.78; 95% CI 0.58 to 1.05).',
    'Read the FDA approval summary',
    'https://www.fda.gov/drugs/cancer-approvals/fda-approves-darolutamide-metastatic-castration-sensitive-prostate-cancer',
    'fda_approval',
    'published',
    0,
    '2026-12-06T08:00:00Z',
    'U.S. FDA',
    '2026-12-06',
    '2025-06-03T00:00:00Z',
    'US_FDA',
    'regular',
    false,
    'clear'
  ),
  (
    'c1a50006-0006-4006-8006-000000000006',
    'Phase III Trial · Supportive Care',
    'Supportive Care',
    'Low-dose 5 mg olanzapine reduced delayed nausea after cisplatin chemotherapy',
    'In a randomized Phase III trial of 710 enrolled patients, adding a low 5 mg evening dose of olanzapine to standard three-drug anti-nausea medicine prevented vomiting and reduced the need for extra nausea medicine during days 2 through 5 after cisplatin chemotherapy. Delayed-phase antiemetic complete response was 79% compared with 66% with placebo.',
    'In nausea prevention studies, complete response means no vomiting and no need for rescue anti-nausea medication, not tumor shrinkage. Nausea often peaks 24 to 120 hours after cisplatin treatment, when patients are back at home; the J-FORCE trial tested 5 mg of olanzapine on days 1 to 4 (half the older 10 mg dose) alongside aprepitant, palonosetron, and dexamethasone to limit daytime drowsiness. One patient each in the olanzapine group experienced treatment-related grade 3 sleepiness or constipation, so evening dosing and reviewing other sedating medicines with a care team remain important.',
    'Study context and limits: Phase III double-blind J-FORCE trial across 26 hospitals in Japan; 710 patients with solid tumors (excluding blood cancers) scheduled for first-time cisplatin (>=50 mg/m2) were enrolled, and 705 were included in the efficacy analysis (280/354 [79%] vs 231/351 [66%]; p < 0.0001). Results apply to cisplatin-based solid-tumor chemotherapy, and gains may differ with less emetogenic regimens.',
    'Read the study record summary',
    'https://pubmed.ncbi.nlm.nih.gov/31838011/',
    'phase_3_trial',
    'published',
    0,
    '2026-12-06T07:00:00Z',
    'The Lancet Oncology (PubMed)',
    '2026-12-06',
    '2019-12-11T00:00:00Z',
    'GLOBAL_TRIAL',
    'not_applicable',
    true,
    'clear'
  )
on conflict (id) do update set
  badge = excluded.badge,
  cancer_tag = excluded.cancer_tag,
  headline = excluded.headline,
  why_it_matters = excluded.why_it_matters,
  layer_two_body = excluded.layer_two_body,
  study_context = excluded.study_context,
  primary_source_label = excluded.primary_source_label,
  primary_source_url = excluded.primary_source_url,
  evidence_stage = excluded.evidence_stage,
  status = excluded.status,
  nod_count = excluded.nod_count,
  published_at = excluded.published_at,
  source_name = excluded.source_name,
  edition_date = excluded.edition_date,
  source_published_at = excluded.source_published_at,
  jurisdiction = excluded.jurisdiction,
  approval_pathway = excluded.approval_pathway,
  is_supportive_care = excluded.is_supportive_care,
  retraction_status = excluded.retraction_status;
