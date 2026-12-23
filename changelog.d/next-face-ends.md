### History

- Extrusions and cuts that end at the next face now rebuild in more cases. One flat face must end
  the whole step, but it can have any outline, and bores and rounded corners along the extrude no
  longer stop it.
- A cut that removes what lies outside its sketch now rebuilds with a fixed depth when the file's
  stored faces show one flat end with more of the part behind it.
- A step stopped by a curved face now names the kind of face when the source states it.
