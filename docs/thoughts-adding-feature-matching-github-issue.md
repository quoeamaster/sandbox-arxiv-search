# steps to linkup github issues and local dev branch and PR (auto close of issue after merge)

## create feature issue on github website (OR through git CLI)

• Open your repository on GitHub and create a new Issue (e.g., "Add user dark mode").
• Note the issue number assigned to it (e.g., #42).

## create local branch

```bash
git checkout main                       # make sure in main branch
git pull origin main                    # get updates before branching
git checkout -b feature/{issue-number}-add-dark-mode   # create issue matching the issue number (e.g. #42 above)
```

## implement feature and commit back to github

```bash
git add .
git commit -m "feat: add dark mode toggle (#42)"    # remember the issue-number above
git push -u origin feature/{issue-number}-add-dark-mode
```

## PR

on github webpage, you should see a new branch added and suggested to do a pull request `Compare & pull request`

if all is good, mergable and unit test passes; then add a comment including any of the following keywords
- Closes \#{issue-number}
- Fixes \#{issue-number}
- Resolves \#{issue-number}

once the merge is successful, the issue should be auto-closed.